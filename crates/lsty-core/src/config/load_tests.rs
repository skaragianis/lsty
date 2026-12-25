use std::{
    collections::BTreeMap, ffi::OsString, fs, path::Path, time::Duration,
};

use lsty_scripttest::workspace_root;

use super::{
    Config, DetailPosition, Filter, Hidden, LineNumbers, Paths, Value,
    Warning, find_paths, is_option, layer_project, load, set,
};
use crate::{errs::SetIn, sortfield::SortField, todotxt::Priority};

fn paths_for(file: &Path) -> Paths {
    Paths {
        config_file: file.to_path_buf(),
        keys_file: "keys.toml".into(),
        themes_dir: "themes".into(),
        state_dir: "state".into(),
        explicit: false,
    }
}

fn load_text(text: impl AsRef<[u8]>) -> (Config, Vec<Warning>) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    fs::write(&file, text).unwrap();
    load(&paths_for(&file), Path::new("/"), false)
}

fn letter(c: char) -> Priority {
    Priority::new(c as u8).expect("letter")
}

fn messages(warnings: &[Warning]) -> Vec<String> {
    warnings
        .iter()
        .map(|w| format!("{}|{}", w.source, w.message()))
        .collect()
}

#[test]
fn no_file_gives_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("none.toml");
    let (cfg, warnings) = load(&paths_for(&file), Path::new("/"), false);
    assert_eq!((cfg, warnings), (Config::default(), Vec::new()));
}

#[test]
fn defaults() {
    let want = Config {
        theme: "catppuccin-frappe".into(),
        leader: "\\".into(),
        include_creation: true,
        auto_archive: false,
        keep_priority: true,
        keep_adding: false,
        inherit_project: true,
        inherit_context: false,
        mouse: true,
        default_priority: None,
        priority_range: letter('D'),
        upcoming_days: 7,
        hidden_tasks: vec![Hidden::Later, Hidden::Archive, Hidden::Done],
        sort: SortField::File,
        show_sidebar: true,
        sidebar_min_width: 80,
        show_detail: true,
        list_lines: 3,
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
    };
    assert_eq!(Config::default(), want);
}

const EVERY_OPTION: &str = r#"
theme = "latte"
leader = ","
include_creation = false
auto_archive = true
keep_priority = false
keep_adding = true
inherit_project = false
inherit_context = true
mouse = false
default_priority = "c"
priority_range = "F"
upcoming_days = 3
hidden_tasks = ["blocked", "done"]
sort = "due"
show_sidebar = false
sidebar_min_width = 0
show_detail = false
list_lines = 4
show_ids = false
detail_min_width = 10
detail_position = "bottom"
line_numbers = "relative"
lock_timeout = "5s"
claim_stale_after = "1h30m"
start_filter = "Urgent"
paste_command = "wl-paste"
copy_command = "wl-copy"
default_file = "~/todo.txt"

[hints]
normal = ["help"]

[filters]
Urgent = "pri:A"
"#;

#[test]
fn every_option_is_read() {
    let (cfg, warnings) = load_text(EVERY_OPTION);
    let mut want = Config {
        theme: "latte".into(),
        leader: ",".into(),
        include_creation: false,
        auto_archive: true,
        keep_priority: false,
        keep_adding: true,
        inherit_project: false,
        inherit_context: true,
        mouse: false,
        default_priority: Some(letter('C')),
        priority_range: letter('F'),
        upcoming_days: 3,
        hidden_tasks: vec![Hidden::Blocked, Hidden::Done],
        sort: SortField::Due,
        show_sidebar: false,
        sidebar_min_width: 0,
        show_detail: false,
        list_lines: 4,
        show_ids: false,
        detail_min_width: 10,
        detail_position: DetailPosition::Bottom,
        line_numbers: LineNumbers::Relative,
        lock_timeout: Duration::from_secs(5),
        claim_stale_after: Duration::from_mins(90),
        start_filter: Some("Urgent".into()),
        paste_command: Some("wl-paste".into()),
        copy_command: Some("wl-copy".into()),
        default_file: Some("~/todo.txt".into()),
        ..Config::default()
    };
    want.hints.insert("normal".into(), vec!["help".into()]);
    want.filters.push(Filter {
        name: "Urgent".into(),
        query: "pri:A".into(),
    });
    assert_eq!(cfg, want);
    assert_eq!(warnings, Vec::new());
}

#[test]
fn no_config_reads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    fs::write(&file, "auto_archive = true").unwrap();
    let (cfg, warnings) = load(&paths_for(&file), Path::new("/"), true);
    assert!(!cfg.auto_archive && cfg.no_config);
    assert_eq!(warnings, Vec::new());
}

#[test]
fn syntax_error_gives_defaults_and_one_warning() {
    let (cfg, warnings) =
        load_text("theme = \"x\"\nauto_archive = true\n= oops\n");
    assert_eq!(cfg, Config::default());
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message().starts_with("line 3:"), "{warnings:?}");
}

/// Text and the line its syntax error is reported on.
const SYNTAX_LINES: &[(&str, &str)] = &[
    ("a = \"\"\"\nx\n", "line 2:"),
    ("a = \"\"\"\nx\n\n", "line 3:"),
    ("a = 1\nb = \"\"\"\nx", "line 3:"),
    ("a = 1\n  y\n", "line 2:"),
    ("a = 1\r\nb = = 3\r\n", "line 2:"),
    ("a = = 1\nb = 2\nc = 3\n", "line 1:"),
    (
        "b = 99999999999999999999\na = 99999999999999999998\n",
        "line 1: 99999999999999999999 is out",
    ),
    (
        "t = {b = 99999999999999999999, a = 99999999999999999998}\n",
        "line 1: 99999999999999999999 is out",
    ),
    (
        "x = [99999999999999999999]\n[t]\na = 99999999999999999998\n",
        "line 1: 99999999999999999999 is out",
    ),
    (
        "a = 99999999999999999999\n",
        "line 1: 99999999999999999999 is out",
    ),
    (
        "a = 1\n[t]\nb = 0xFFFFFFFFFFFFFFFFF\n",
        "line 3: 0xFFFFFFFFFFFFFFFFF is out",
    ),
    ("a = 1e999\n", "line 1: 1e999 is out of range for float64"),
    (
        "a = 1_0e999\n",
        "line 1: 1_0e999 is out of range for float64",
    ),
    (
        "x = 1\n[hints]\nnormal = [1e999]\n",
        "line 3: 1e999 is out of range for float64",
    ),
    (
        "a = 1e999\nb = 99999999999999999999\n",
        "line 1: 1e999 is out of range for float64",
    ),
];

#[test]
fn syntax_error_lines() {
    for (text, want) in SYNTAX_LINES {
        let (cfg, warnings) = load_text(text);
        assert_eq!(cfg, Config::default(), "{text:?}");
        assert_eq!(warnings.len(), 1, "{text:?}");
        assert!(
            warnings[0].message().starts_with(want),
            "{text:?}: {warnings:?}"
        );
    }
}

#[test]
fn invalid_utf8_is_a_syntax_warning() {
    let (cfg, warnings) = load_text(b"a = 1\nb = \xff\n");
    assert_eq!(cfg, Config::default());
    assert_eq!(
        messages(&warnings),
        ["config.toml|line 2: invalid UTF-8 byte: 0xff"]
    );
}

/// Name, text and the warnings it gives.
type WarningRow = (&'static str, &'static str, &'static [&'static str]);

const WARNINGS: &[WarningRow] = &[
    (
        "unknown option",
        "colour = \"red\"\nauto_archive = true",
        &[r#"unknown option "colour""#],
    ),
    (
        "unknown table",
        "[extra]\nx = 1",
        &[r#"unknown option "extra""#],
    ),
    (
        "removed option",
        "inline_projects = true",
        &[r#"unknown option "inline_projects""#],
    ),
    (
        "dotted unknown",
        "colour.x = 1",
        &[r#"unknown option "colour""#],
    ),
    (
        "nested unknown",
        "[colour.x]\ny = 1",
        &[r#"unknown option "colour""#],
    ),
    (
        "dotted unknown warns once",
        "colour.x = 1\ncolour.y = 2",
        &[r#"unknown option "colour""#],
    ),
    (
        "dotted under string",
        "theme.x = 1",
        &["theme: expected string"],
    ),
    (
        "nested filter",
        "[filters]\nM.n = \"3\"",
        &["filters.M: expected string"],
    ),
    (
        "wrong type",
        r#"auto_archive = "yes""#,
        &["auto_archive: expected bool"],
    ),
    (
        "line numbers",
        r#"line_numbers = "both""#,
        &[
            r#"line_numbers: "both" is not one of hybrid, absolute, relative, off"#,
        ],
    ),
    (
        "detail position",
        r#"detail_position = "left""#,
        &[r#"detail_position: "left" is not one of right, bottom"#],
    ),
    (
        "sort",
        r#"sort = "size""#,
        &[
            r#"sort: "size" is not one of manual, file, priority, due, created, alpha, done"#,
        ],
    ),
    (
        "hidden tasks",
        r#"hidden_tasks = ["later", "foo", "done", "later"]"#,
        &[r#"hidden_tasks: unknown value "foo""#],
    ),
    (
        "hidden tasks wrong type",
        r#"hidden_tasks = "later""#,
        &["hidden_tasks: expected list of strings"],
    ),
    (
        "hidden tasks with a number",
        r#"hidden_tasks = ["later", 1]"#,
        &["hidden_tasks: expected list of strings"],
    ),
    (
        "filter wrong type",
        "[filters]\nUrgent = 5",
        &["filters.Urgent: expected string"],
    ),
    (
        "hints wrong type",
        "[hints]\nnormal = 5",
        &["hints.normal: expected list of strings"],
    ),
    (
        "hint key with a control character",
        "[hints]\n\"a\\u001bb\" = 5",
        &["hints.a\\x1bb: expected list of strings"],
    ),
    (
        "filter key with a control character",
        "[filters]\n\"a\\u001bb\" = 5",
        &["filters.a\\x1bb: expected string"],
    ),
    (
        "filters not a table",
        "filters = 5",
        &["filters: expected table"],
    ),
    (
        "hints not a table",
        "hints = []",
        &["hints: expected table"],
    ),
    (
        "file order",
        "upcoming_days = 0\nauto_archive = 1\ncolour = 2",
        &[
            "upcoming_days: 0 must be 1 to 9999",
            "auto_archive: expected bool",
            r#"unknown option "colour""#,
        ],
    ),
    (
        "dotted hints around another option",
        "hints.a = [\"x\"]\ncolour = \"r\"\nhints.b = 5",
        &[
            r#"unknown option "colour""#,
            "hints.b: expected list of strings",
        ],
    ),
    (
        "table split across the file",
        "[filters]\nb=\"1\"\n[colour]\n[filters.c]\nd = 1",
        &[r#"unknown option "colour""#, "filters.c: expected string"],
    ),
    (
        "names are quoted as text",
        "\"a\\\"b\\n\" = 1",
        &[r#"unknown option "a\"b\n""#],
    ),
    (
        "bad duration",
        r#"lock_timeout = "fast""#,
        &[
            r#"lock_timeout: "fast" is not a duration such as 500ms, 2s, 4h or 2d"#,
        ],
    ),
    (
        "wrap was renamed",
        "wrap = false",
        &["wrap is now list_lines"],
    ),
    (
        "list_rows was renamed",
        "list_rows = 4",
        &["list_rows is now list_lines"],
    ),
    (
        "an action name is no option",
        "more_rows = 3",
        &[r#"unknown option "more_rows""#],
    ),
    (
        "float is not an integer",
        "detail_min_width = 1.5",
        &["detail_min_width: expected integer"],
    ),
    (
        "non-ascii letter that uppercases to S",
        r#"priority_range = "ſ""#,
        &[r#"priority_range: "ſ" must be one letter A-Z"#],
    ),
    (
        "non-ascii letter whose low byte is A",
        r#"priority_range = "Ł""#,
        &[r#"priority_range: "Ł" must be one letter A-Z"#],
    ),
];

#[test]
fn warnings_rows() {
    for (name, text, want) in WARNINGS {
        let (_, warnings) = load_text(text);
        let want: Vec<String> =
            want.iter().map(|m| format!("config.toml|{m}")).collect();
        assert_eq!(messages(&warnings), want, "{name}");
    }
}

/// Text, a reader of the field, and what it reads, as text.
type ValueRow = (
    &'static str,
    &'static str,
    fn(&Config) -> String,
    &'static str,
    usize,
);

fn auto_archive(c: &Config) -> String {
    c.auto_archive.to_string()
}
fn line_numbers(c: &Config) -> String {
    c.line_numbers.as_str().into()
}
fn detail_position(c: &Config) -> String {
    c.detail_position.as_str().into()
}
fn sort(c: &Config) -> String {
    c.sort.as_str().into()
}
fn hidden(c: &Config) -> String {
    c.hidden_tasks
        .iter()
        .map(|h| h.as_str())
        .collect::<Vec<_>>()
        .join(",")
}
fn default_priority(c: &Config) -> String {
    c.default_priority.map_or_default(|p| p.to_string())
}
fn priority_range(c: &Config) -> String {
    c.priority_range.to_string()
}
fn upcoming(c: &Config) -> String {
    c.upcoming_days.to_string()
}
fn sidebar(c: &Config) -> String {
    c.sidebar_min_width.to_string()
}
fn list_lines(c: &Config) -> String {
    c.list_lines.to_string()
}
fn detail(c: &Config) -> String {
    c.detail_min_width.to_string()
}
fn lock_timeout(c: &Config) -> String {
    format!("{:?}", c.lock_timeout)
}
fn claim(c: &Config) -> String {
    (c.claim_stale_after.as_secs() / 3600).to_string()
}
fn filters(c: &Config) -> String {
    c.filters
        .iter()
        .map(|f| format!("{}={}", f.name, f.query))
        .collect::<Vec<_>>()
        .join(",")
}
fn hints(c: &Config) -> String {
    format!("{:?}", c.hints)
}
fn default_file(c: &Config) -> String {
    format!("{:?}", c.default_file)
}
fn start_filter(c: &Config) -> String {
    format!("{:?}", c.start_filter)
}
fn paste(c: &Config) -> String {
    format!("{:?}", c.paste_command)
}
fn copy(c: &Config) -> String {
    format!("{:?}", c.copy_command)
}

const VALUES: &[ValueRow] = &[
    (
        "the rest is read",
        "colour = \"red\"\nauto_archive = true",
        auto_archive,
        "true",
        1,
    ),
    (
        "default kept, string for a bool",
        r#"auto_archive = "yes""#,
        auto_archive,
        "false",
        1,
    ),
    (
        "default kept, unknown line numbers",
        r#"line_numbers = "both""#,
        line_numbers,
        "hybrid",
        1,
    ),
    ("sort default kept", r#"sort = "size""#, sort, "manual", 1),
    ("sort alpha", r#"sort = "alpha""#, sort, "alpha", 0),
    ("sort file", r#"sort = "file""#, sort, "manual", 0),
    (
        "detail position default kept",
        r#"detail_position = "left""#,
        detail_position,
        "right",
        1,
    ),
    (
        "detail position bottom",
        r#"detail_position = "bottom""#,
        detail_position,
        "bottom",
        0,
    ),
    (
        "detail position right",
        r#"detail_position = "right""#,
        detail_position,
        "right",
        0,
    ),
    (
        "line numbers hybrid",
        r#"line_numbers = "hybrid""#,
        line_numbers,
        "hybrid",
        0,
    ),
    (
        "line numbers absolute",
        r#"line_numbers = "absolute""#,
        line_numbers,
        "absolute",
        0,
    ),
    (
        "hidden tasks archive",
        r#"hidden_tasks = ["archive"]"#,
        hidden,
        "archive",
        0,
    ),
    (
        "line numbers off",
        r#"line_numbers = "off""#,
        line_numbers,
        "off",
        0,
    ),
    (
        "hidden tasks",
        r#"hidden_tasks = ["later", "foo", "done", "later"]"#,
        hidden,
        "later,done",
        1,
    ),
    ("hidden tasks empty", "hidden_tasks = []", hidden, "", 0),
    (
        "default priority lowercase",
        r#"default_priority = "b""#,
        default_priority,
        "B",
        0,
    ),
    (
        "default priority two letters",
        r#"default_priority = "BC""#,
        default_priority,
        "",
        1,
    ),
    (
        "default priority digit",
        r#"default_priority = "1""#,
        default_priority,
        "",
        1,
    ),
    (
        "dotless i",
        r#"default_priority = "ı""#,
        default_priority,
        "",
        1,
    ),
    (
        "empty default priority",
        r#"default_priority = """#,
        default_priority,
        "",
        0,
    ),
    (
        "priority range lowercase",
        r#"priority_range = "f""#,
        priority_range,
        "F",
        0,
    ),
    (
        "priority range empty",
        r#"priority_range = """#,
        priority_range,
        "D",
        1,
    ),
    ("zero days", "upcoming_days = 0", upcoming, "7", 1),
    ("negative days", "upcoming_days = -1", upcoming, "7", 1),
    ("valid days", "upcoming_days = 14", upcoming, "14", 0),
    ("too many days", "upcoming_days = 10000", upcoming, "7", 1),
    ("negative width", "sidebar_min_width = -1", sidebar, "80", 1),
    ("float width", "detail_min_width = 1.5", detail, "120", 1),
    ("zero lines", "list_lines = 0", list_lines, "3", 1),
    ("five lines", "list_lines = 5", list_lines, "5", 0),
    (
        "old name counts beside a table",
        "list_rows = 5\n[hints]\nnormal = [\"help\"]",
        list_lines,
        "5",
        1,
    ),
    (
        "new name wins before the old",
        "list_lines = 5\nlist_rows = 4",
        list_lines,
        "5",
        1,
    ),
    (
        "new name wins after the old",
        "list_rows = 4\nlist_lines = 5",
        list_lines,
        "5",
        1,
    ),
    ("wrap does not count", "wrap = 5", list_lines, "3", 1),
    (
        "timeout in milliseconds",
        r#"lock_timeout = "500ms""#,
        lock_timeout,
        "500ms",
        0,
    ),
    (
        "zero timeout",
        r#"lock_timeout = "0s""#,
        lock_timeout,
        "2s",
        1,
    ),
    (
        "not a duration",
        r#"lock_timeout = "fast""#,
        lock_timeout,
        "2s",
        1,
    ),
    ("integer timeout", "lock_timeout = 2", lock_timeout, "2s", 1),
    (
        "stale after in days",
        r#"claim_stale_after = "2d""#,
        claim,
        "48",
        0,
    ),
    (
        "filters keep file order",
        "[filters]\nUrgent = \"a\"\nAgents = \"b\"",
        filters,
        "Urgent=a,Agents=b",
        0,
    ),
    (
        "order is not alphabetical",
        "[filters]\nZ = \"a\"\nA = \"b\"\nM = \"c\"",
        filters,
        "Z=a,A=b,M=c",
        0,
    ),
    (
        "bad filter dropped",
        "[filters]\nUrgent = 5\nOk = \"x\"",
        filters,
        "Ok=x",
        1,
    ),
    (
        "hints table",
        "[hints]\nnormal = [\"toggle_complete\", \"help\"]",
        hints,
        r#"{"normal": ["toggle_complete", "help"]}"#,
        0,
    ),
    (
        "empty default file",
        r#"default_file = """#,
        default_file,
        "None",
        0,
    ),
    (
        "empty start filter",
        r#"start_filter = """#,
        start_filter,
        "None",
        0,
    ),
    (
        "empty paste command",
        r#"paste_command = """#,
        paste,
        "None",
        0,
    ),
    (
        "empty copy command",
        r#"copy_command = """#,
        copy,
        "None",
        0,
    ),
    (
        "default file kept",
        r#"default_file = "~/t.txt""#,
        default_file,
        r#"Some("~/t.txt")"#,
        0,
    ),
];

#[test]
fn values_rows() {
    for (name, text, field, want, count) in VALUES {
        let (cfg, warnings) = load_text(text);
        assert_eq!(field(&cfg), *want, "{name}");
        assert_eq!(warnings.len(), *count, "{name}: {warnings:?}");
    }
}

#[test]
fn explicit_missing_file_warns() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("none.toml");
    let text = missing.to_str().unwrap().to_owned();
    let vars = |k: &str| (k == "LSTY_CONFIG").then(|| OsString::from(&text));
    let paths = find_paths(&vars, Some(Path::new("/h")));
    let (cfg, warnings) = load(&paths, Path::new("/"), false);
    assert_eq!(cfg, Config::default());
    assert_eq!(
        messages(&warnings),
        [format!("config.toml|{text} not found")]
    );
}

#[test]
fn unreadable_file_warns_with_the_system_message() {
    let dir = tempfile::tempdir().unwrap();
    let (cfg, warnings) = load(&paths_for(dir.path()), Path::new("/"), false);
    assert_eq!(cfg, Config::default());
    assert_eq!(
        messages(&warnings),
        [format!(
            "config.toml|read {}: is a directory",
            dir.path().display()
        )]
    );
}

#[test]
fn warning_formats_for_stderr() {
    let (_, warnings) = load_text(r#"auto_archive = "yes""#);
    assert_eq!(
        warnings[0].to_string(),
        "lsty: warning: config.toml: auto_archive: expected bool"
    );
}

fn value(text: &str) -> Value {
    match text {
        "true" => Value::Bool(true),
        _ if let Ok(n) = text.parse::<i64>() => Value::Int(n),
        _ if text.starts_with('[') => Value::List(
            text.trim_matches(|c| c == '[' || c == ']')
                .split(", ")
                .map(|i| i.trim_matches('"').to_owned())
                .collect(),
        ),
        _ if text.starts_with('{') => Value::Other,
        _ => Value::Str(text.trim_matches('"').to_owned()),
    }
}

/// Name, option, value, and the reasons (empty when accepted).
type SetRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const SETS: &[SetRow] = &[
    ("bool", "auto_archive", "true", &[]),
    (
        "wrong type",
        "auto_archive",
        "\"yes\"",
        &["auto_archive: expected bool"],
    ),
    ("letter uppercased", "priority_range", "\"f\"", &[]),
    (
        "too small",
        "upcoming_days",
        "0",
        &["upcoming_days: 0 must be 1 to 9999"],
    ),
    (
        "too large",
        "upcoming_days",
        "10000",
        &["upcoming_days: 10000 must be 1 to 9999"],
    ),
    (
        "choice",
        "line_numbers",
        "\"both\"",
        &[
            r#"line_numbers: "both" is not one of hybrid, absolute, relative, off"#,
        ],
    ),
    (
        "position choice",
        "detail_position",
        "\"left\"",
        &[r#"detail_position: "left" is not one of right, bottom"#],
    ),
    ("list", "hidden_tasks", "[\"blocked\", \"blocked\"]", &[]),
    (
        "bad list task",
        "hidden_tasks",
        "[\"later\", \"foo\"]",
        &[r#"hidden_tasks: unknown value "foo""#],
    ),
    (
        "unknown",
        "colour",
        "\"red\"",
        &[r#"unknown option "colour""#],
    ),
    (
        "tables are not set",
        "hints",
        "{}",
        &[r#"unknown option "hints""#],
    ),
];

#[test]
fn set_rows() {
    let start = Config::default();
    for (name, option, raw, want) in SETS {
        let got = set(&start, option, &value(raw));
        match (got, want.is_empty()) {
            (Ok(changed), true) => assert_ne!(changed, start, "{name}"),
            (Err(reasons), false) => {
                let reasons: Vec<_> =
                    reasons.iter().map(ToString::to_string).collect();
                assert_eq!(reasons, *want, "{name}");
            }
            (got, _) => panic!("{name}: {got:?}"),
        }
    }
}

#[test]
fn set_changes_only_the_named_option() {
    let start = Config::default();
    let got = set(&start, "priority_range", &Value::Str("f".into())).unwrap();
    assert_eq!(
        got,
        Config {
            priority_range: letter('F'),
            ..start.clone()
        }
    );
    let got =
        set(&start, "hidden_tasks", &value("[\"blocked\", \"blocked\"]"))
            .unwrap();
    assert_eq!(got.hidden_tasks, [Hidden::Blocked]);
}

#[test]
fn is_option_rows() {
    assert!(is_option("auto_archive"));
    assert!(is_option("hints"));
    assert!(is_option("filters"));
    assert!(!is_option("frob"));
}

#[test]
fn relative_file_is_read_from_the_given_folder() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("rel.toml"), "claim_stale_after = \"2h\"\n")
        .unwrap();
    let paths = paths_for(Path::new("rel.toml"));
    let (cfg, warnings) = load(&paths, dir.path(), false);
    assert_eq!(
        (cfg.claim_stale_after, warnings),
        (Duration::from_hours(2), Vec::new())
    );
}

#[test]
fn a_project_file_layers_over_the_home_one() {
    let home = "show_ids = false\ntheme = \"nord\"\npaste_command = \"p\"\n\
                list_lines = 4\n\
                [filters]\nwork = \"+w\"\nhome = \"@h\"\n\
                [hints]\nnormal = [\"a\"]\nvisual = [\"v\"]\n";
    let (mut cfg, _) = load_text(home);
    assert!(cfg.project_files.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("project.toml");
    let text = "show_ids = true\ntheme = \"dracula\"\ncopy_command = \"c\"\n\
                default_file = \"d\"\npaste_command = \"x\"\nlist_rows = 5\n\
                [filters]\nwork = \"+p\"\nnew = \"@n\"\n\
                [hints]\nnormal = [\"b\"]\n";
    fs::write(&file, text).unwrap();
    let from = file.display().to_string();
    let warnings = layer_project(&mut cfg, &file, Path::new("/"));
    let refused =
        |o: &str| format!("{from}|{o}: only the home config sets it, ignored");
    assert_eq!(
        messages(&warnings),
        [
            refused("copy_command"),
            refused("default_file"),
            refused("paste_command"),
            format!("{from}|list_rows is now list_lines")
        ]
    );
    let set = (cfg.show_ids, cfg.theme.as_str(), cfg.list_lines);
    assert_eq!(set, (true, "dracula", 5));
    assert_eq!(cfg.project_file.as_ref(), Some(&file));
    let files: Vec<_> = cfg.project_files.iter().collect();
    assert_eq!(
        files,
        [
            (&"list_lines".to_owned(), &file),
            (&"show_ids".to_owned(), &file),
            (&"theme".to_owned(), &file)
        ]
    );
    assert_eq!(cfg.paste_command.as_deref(), Some("p"));
    assert_eq!((&cfg.copy_command, &cfg.default_file), (&None, &None));
    assert_eq!(filters(&cfg), "work=+p,home=@h,new=@n");
    assert_eq!(hints(&cfg), r#"{"normal": ["b"], "visual": ["v"]}"#);
}

#[test]
fn a_project_file_without_a_theme_or_with_a_syntax_error() {
    let home = "show_ids = false\ntheme = \"nord\"\n";
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("project.toml");
    let from = file.display().to_string();
    let (mut cfg, _) = load_text(home);
    fs::write(&file, "show_ids = true\n").unwrap();
    assert_eq!(layer_project(&mut cfg, &file, Path::new("/")), []);
    assert!(cfg.show_ids && !cfg.project_files.contains_key("theme"));
    fs::write(&file, "").unwrap();
    layer_project(&mut cfg, &file, Path::new("/"));
    assert_eq!(cfg.project_file.as_ref(), Some(&file));
    fs::write(&file, "show_ids = [\n").unwrap();
    let warnings = layer_project(&mut cfg, &file, Path::new("/"));
    assert_eq!(messages(&warnings).len(), 1);
    assert_eq!(warnings[0].source, SetIn::File(from));
    assert!(cfg.show_ids);
}

/// The names of the scalar options: every field of `Config` but the
/// tables and `no_config`. A new field fails to compile here until it is
/// named.
macro_rules! scalar_options {
    ($($name:ident),* $(,)?) => {{
        let Config {
            $($name: _,)* hints: _, filters: _, project_file: _,
            project_files: _, no_config: _,
        } = Config::default();
        [$(stringify!($name)),*]
    }};
}

#[test]
fn the_readme_lists_every_option_once_with_its_default() {
    let readme = workspace_root().join("README.md");
    let text = fs::read_to_string(readme).unwrap();
    let section = text.split("### Configuration").nth(1).unwrap();
    let section = section.split("\n## ").next().unwrap();
    let rows: Vec<(&str, &str)> = section
        .lines()
        .filter_map(|line| {
            let mut cells = line.split('|').map(str::trim).skip(1);
            let name = cells.next()?.strip_prefix('`')?.strip_suffix('`')?;
            Some((name, cells.next()?.trim_matches('`')))
        })
        .collect();
    let mut listed: Vec<&str> = rows.iter().map(|row| row.0).collect();
    listed.sort_unstable();
    let mut names = scalar_options!(
        theme,
        leader,
        include_creation,
        auto_archive,
        keep_priority,
        keep_adding,
        inherit_project,
        inherit_context,
        mouse,
        default_priority,
        priority_range,
        upcoming_days,
        hidden_tasks,
        sort,
        show_sidebar,
        sidebar_min_width,
        show_detail,
        list_lines,
        show_ids,
        detail_min_width,
        detail_position,
        line_numbers,
        lock_timeout,
        claim_stale_after,
        start_filter,
        paste_command,
        copy_command,
        default_file,
    );
    names.sort_unstable();
    assert_eq!(listed, names);
    for (name, default) in rows {
        let value = if default == "unset" { "\"\"" } else { default };
        let got = load_text(format!("{name} = {value}"));
        assert_eq!(got, (Config::default(), Vec::new()), "{name}");
    }
    for table in ["[filters]", "[hints]"] {
        assert!(section.contains(table), "{table}");
    }
}

#[test]
fn the_readme_names_the_pinned_rust_version() {
    let root = workspace_root();
    let read = |name| fs::read_to_string(root.join(name)).unwrap();
    let field = |text: &str, key| {
        let line = text.lines().find(|line| line.starts_with(key)).unwrap();
        line.split('"').nth(1).unwrap().to_owned()
    };
    let readme = read("README.md");
    let minimum = field(&read("Cargo.toml"), "rust-version");
    let pinned = field(&read("rust-toolchain.toml"), "channel");
    assert!(
        readme.contains(&format!("badge/rust-{minimum}%2B")),
        "{minimum}"
    );
    assert!(readme.contains(&format!("pins Rust {pinned} ")), "{pinned}");
    let need = format!("With Rust {minimum} or newer");
    assert!(readme.contains(&need), "{need}");
}

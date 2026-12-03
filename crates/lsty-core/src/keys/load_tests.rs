use std::{fs, io, path::Path};

use lsty_scripttest::holds;

use super::{
    Keymap,
    actions::{Action, Mode},
    actions_tests::{MOVING, motions},
    defaults::defaults,
    fuzzing::keys_property,
    load,
    matcher::Binding,
};
use crate::config::{Config, Warning};

fn load_text(
    text: impl AsRef<[u8]>,
    no_config: bool,
    leader: &str,
) -> (Keymap, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("keys.toml");
    fs::write(&file, text).unwrap();
    let (keymap, warnings) = load(&file, Path::new("/"), no_config, leader);
    (keymap, messages(&warnings))
}

fn messages(warnings: &[Warning]) -> Vec<String> {
    warnings
        .iter()
        .map(|w| format!("{}|{}", w.source, w.message))
        .collect()
}

fn keys_warning(msg: &str) -> String {
    format!("keys.toml|{msg}")
}

#[test]
fn defaults_load_without_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("none.toml");
    let (keymap, warnings) = load(&missing, Path::new("/"), false, "<Space>");
    assert_eq!(warnings.len(), 0, "28.8 {warnings:?}");
    for mode in Mode::ALL {
        for &(action, written) in defaults(mode) {
            assert_eq!(
                keymap.keys(mode, action),
                written,
                "28.8 [{}] {action}",
                mode.as_str()
            );
        }
    }
    assert_eq!(
        keymap.keys(Mode::Normal, Action::Quit),
        ["q", "ZZ", "ZQ", "<C-q>"],
        "28.35"
    );
}

// The keys for people who do not use vim: each one is in its mode's
// table and is the action's key there. The guards below it
// (`defaults_have_no_conflicts`, `bindings_of_a_mode_are_unique`) cover
// that none is bound twice.
#[test]
fn the_plain_keys_are_bound_by_default() {
    use Action::*;
    use Mode::{Command, Detail, Insert, Normal, Panel, Picker, Visual};
    let moving = [Normal, Visual, Panel, Detail, Mode::Help, Picker];
    let motions = [
        (PageDown, "<PageDown>"),
        (PageUp, "<PageUp>"),
        (GoTop, "<Home>"),
        (GoBottom, "<End>"),
    ];
    let one = [
        (Normal, Delete, "<Del>"),
        (Visual, Delete, "<Del>"),
        (Detail, Delete, "<Del>"),
        (Normal, MoveTaskDown, "<A-Down>"),
        (Normal, MoveTaskUp, "<A-Up>"),
        (Visual, MoveTaskDown, "<A-Down>"),
        (Visual, MoveTaskUp, "<A-Up>"),
        (Normal, UndoFilter, "<Esc>"),
        (Normal, UndoFilter, "<C-c>"),
        (Normal, EditDescription, "<F2>"),
        (Normal, Help, "<F1>"),
        (Panel, Help, "<F1>"),
        (Detail, Help, "<F1>"),
        (Normal, Quit, "<C-q>"),
        (Panel, Quit, "<C-q>"),
        (Detail, Quit, "<C-q>"),
        (Mode::Help, Quit, "<C-q>"),
        (Picker, Quit, "<C-q>"),
        (Mode::Help, Close, "<F1>"),
        (Panel, Fold, "<Left>"),
        (Panel, Unfold, "<Right>"),
        (Normal, FocusLeft, "<C-w><Left>"),
        (Normal, FocusDown, "<C-w><Down>"),
        (Normal, FocusUp, "<C-w><Up>"),
        (Normal, FocusRight, "<C-w><Right>"),
        (Panel, FocusLeft, "<C-w><Left>"),
        (Panel, FocusDown, "<C-w><Down>"),
        (Panel, FocusUp, "<C-w><Up>"),
        (Panel, FocusRight, "<C-w><Right>"),
        (Insert, LineStart, "<Home>"),
        (Insert, LineEnd, "<End>"),
        (Command, LineEnd, "<C-e>"),
        (Command, HistoryPrev, "<C-p>"),
        (Command, HistoryNext, "<C-n>"),
    ];
    let rows = moving
        .iter()
        .flat_map(|&m| motions.map(|(a, k)| (m, a, k)))
        .chain(one);
    let missing = Path::new("/none.toml");
    let (keymap, _) = load(missing, Path::new("/"), false, "<Space>");
    for (mode, action, key) in rows {
        assert!(
            keymap.keys(mode, action).contains(&key),
            "[{}] {action} {key}",
            mode.as_str()
        );
    }
}

#[test]
fn relative_path_is_taken_from_cwd() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("k.toml"), "[normal]\nrepeat = []").unwrap();
    let (keymap, warnings) =
        load(Path::new("k.toml"), dir.path(), false, "<Space>");
    assert_eq!(warnings.len(), 0);
    assert_eq!(keymap.keys(Mode::Normal, Action::Repeat).len(), 0);
}

#[test]
fn unreadable_file_is_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let (keymap, warnings) =
        load(dir.path(), Path::new("/"), false, "<Space>");
    let got = messages(&warnings);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("keys.toml|read "), "{got:?}");
    assert_eq!(keymap.keys(Mode::Normal, Action::Delete), ["dd", "<Del>"]);
}

#[test]
fn defaults_have_no_conflicts() {
    for mode in Mode::ALL {
        let all: Vec<Vec<_>> = defaults(mode)
            .iter()
            .flat_map(|&(_, written)| written)
            .map(|w| super::parse_keys(w, None).unwrap())
            .collect();
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                let clash = i != j && b.starts_with(a);
                assert!(
                    !clash,
                    "28.9 [{}] {a:?} clashes with {b:?}",
                    mode.as_str()
                );
            }
        }
    }
}

struct Row {
    case: &'static str,
    text: &'static str,
    no_config: bool,
    leader: &'static str,
    mode: Mode,
    action: Action,
    want: &'static [&'static str],
    warnings: &'static [&'static str],
}

const BASE: Row = Row {
    case: "",
    text: "",
    no_config: false,
    leader: "<Space>",
    mode: Mode::Normal,
    action: Action::Delete,
    want: &[],
    warnings: &[],
};

const X_WARNING: &str =
    r#"[normal] "x" is bound to toggle_complete and delete; delete wins"#;
const Y_WARNING: &str =
    r#"[normal] "Y" is bound to yank and delete; delete wins"#;
const G_WARNING: &str = r#"[normal] "g" is hidden by "gg""#;
const HELP_WARNING: &str =
    r#"[normal] "?" is bound to help and delete; delete wins"#;

const ROWS: &[Row] = &[
    Row {
        case: "28.10 replace",
        text: "[normal]\ndelete = [\"X\"]",
        want: &["X"],
        ..BASE
    },
    Row {
        case: "28.10 others keep",
        text: "[normal]\ndelete = [\"X\"]",
        action: Action::Yank,
        want: &["yy", "Y"],
        ..BASE
    },
    Row {
        case: "28.11 unbind",
        text: "[normal]\nrepeat = []",
        action: Action::Repeat,
        ..BASE
    },
    Row {
        case: "28.12 default loses",
        text: "[normal]\ndelete = [\"x\", \"?\"]",
        action: Action::ToggleComplete,
        want: &[],
        warnings: &[X_WARNING, HELP_WARNING],
        ..BASE
    },
    Row {
        case: "28.12 user wins",
        text: "[normal]\ndelete = [\"x\", \"?\"]",
        want: &["x", "?"],
        warnings: &[X_WARNING, HELP_WARNING],
        ..BASE
    },
    Row {
        case: "a leader of <Space> hides no default",
        text: "[normal]\ncycle_sort = [\"<leader>x\"]",
        action: Action::CycleSort,
        want: &["<leader>x"],
        ..BASE
    },
    Row {
        case: "a late default the user takes is no conflict",
        text: "[normal]\nyank = [\"<Left>\", \"<C-x>\", \"<C-w>w\", \"<C-w>W\", \"<C-w>p\", \"<C-w>o\", \"gv\"]\n\
               [visual]\nyank = [\"o\", \"O\", \"?\", \"<F1>\"]\n\
               [insert]\ncommit = [\"<C-g>\"]\n\
               [command]\nexecute = [\"<C-g>\"]\n\
               [completion]\naccept = [\"<C-g>\"]",
        action: Action::CyclePriorityBack,
        ..BASE
    },
    Row {
        case: "Y taken by another action is no conflict",
        text: "[normal]\nredo = [\"Y\"]",
        action: Action::Yank,
        want: &["yy"],
        ..BASE
    },
    Row {
        case: "* taken by another action is no conflict",
        text: "[normal]\nredo = [\"*\"]",
        action: Action::FilterLikeCursor,
        want: &[],
        ..BASE
    },
    Row {
        case: "<C-o> taken by another action is no conflict",
        text: "[normal]\nredo = [\"<C-o>\"]",
        action: Action::JumpBack,
        want: &[],
        ..BASE
    },
    Row {
        case: "a sequence starting with <C-x> hides no priority key with a warning",
        text: "[normal]\nyank = [\"<C-x>y\"]",
        action: Action::CyclePriorityBack,
        want: &["<Left>"],
        ..BASE
    },
    Row {
        case: "an arrow or <C-x> taken from the priority goes to the user",
        text: "[normal]\nyank = [\"<Left>\", \"<C-x>\"]",
        action: Action::Yank,
        want: &["<Left>", "<C-x>"],
        ..BASE
    },
    Row {
        case: "two user bindings of an arrow still conflict",
        text: "[normal]\ncycle_priority = [\"<Right>\"]\nyank = [\"<Right>\"]",
        action: Action::Yank,
        want: &["<Right>"],
        warnings: &[
            r#"[normal] "<Right>" is bound to cycle_priority and yank; yank wins"#,
        ],
        ..BASE
    },
    Row {
        case: "<C-a> and the arrow raise the priority in the list",
        action: Action::CyclePriority,
        want: &["<C-a>", "<Right>"],
        ..BASE
    },
    Row {
        case: "<C-x> and the arrow lower the priority in the list",
        action: Action::CyclePriorityBack,
        want: &["<C-x>", "<Left>"],
        ..BASE
    },
    Row {
        case: "<C-a> and the arrow raise the priority in a selection",
        mode: Mode::Visual,
        action: Action::CyclePriority,
        want: &["<C-a>", "<Right>"],
        ..BASE
    },
    Row {
        case: "<C-x> and the arrow lower the priority in a selection",
        mode: Mode::Visual,
        action: Action::CyclePriorityBack,
        want: &["<C-x>", "<Left>"],
        ..BASE
    },
    Row {
        case: "<C-a> and the arrow raise the priority in the detail panel",
        mode: Mode::Detail,
        action: Action::CyclePriority,
        want: &["<C-a>", "<Right>"],
        ..BASE
    },
    Row {
        case: "<C-x> and the arrow lower the priority in the detail panel",
        mode: Mode::Detail,
        action: Action::CyclePriorityBack,
        want: &["<C-x>", "<Left>"],
        ..BASE
    },
    Row {
        case: "28.13 later wins",
        text: "[normal]\nyank = [\"Y\"]\ndelete = [\"Y\"]",
        want: &["Y"],
        warnings: &[Y_WARNING],
        ..BASE
    },
    Row {
        case: "28.13 earlier loses",
        text: "[normal]\nyank = [\"Y\"]\ndelete = [\"Y\"]",
        action: Action::Yank,
        warnings: &[Y_WARNING],
        ..BASE
    },
    Row {
        case: "28.14 hidden",
        text: "[normal]\nhelp = [\"g\"]",
        action: Action::Help,
        warnings: &[G_WARNING],
        ..BASE
    },
    Row {
        case: "28.14 a key of the user is not late",
        text: "[normal]\ncycle_priority = [\"<C-a>\"]\nyank = [\"<C-a>y\"]",
        action: Action::CyclePriority,
        warnings: &[r#"[normal] "<C-a>" is hidden by "<C-a>y""#],
        ..BASE
    },
    Row {
        case: "28.14 longer stays",
        text: "[normal]\nhelp = [\"g\"]",
        action: Action::GoTop,
        want: &["gg", "<Home>"],
        warnings: &[G_WARNING],
        ..BASE
    },
    Row {
        case: "28.14 hidden by an insert key",
        text: "[completion]\naccept = [\"<C-w>\", \"<C-w>x\"]",
        mode: Mode::Completion,
        action: Action::Accept,
        want: &["<C-w>"],
        warnings: &[r#"[completion] "<C-w>x" is hidden by "<C-w>""#],
        ..BASE
    },
    Row {
        case: "<C-y> and <C-e> taken from the popup goes to the user",
        text: "[completion]\nnext = [\"<C-y>\", \"<C-e>\"]",
        mode: Mode::Completion,
        action: Action::Next,
        want: &["<C-y>", "<C-e>"],
        ..BASE
    },
    Row {
        case: "an insert rebind of <C-y> reaches the popup quietly",
        text: "[insert]\nword_back = [\"<C-y>\"]",
        mode: Mode::Completion,
        action: Action::Accept,
        want: &["<Tab>", "<CR>"],
        ..BASE
    },
    Row {
        case: "28.15 unknown action",
        text: "[normal]\nfrobnicate = [\"f\"]\n[insert]\nyank = [\"y\"]",
        want: &["dd", "<Del>"],
        warnings: &[
            r#"[normal] unknown action "frobnicate""#,
            r#"[insert] unknown action "yank""#,
        ],
        ..BASE
    },
    Row {
        case: "28.16 unknown mode",
        text: "[vizual]\ndelete = [\"d\"]",
        mode: Mode::Visual,
        want: &["d", "<Del>"],
        warnings: &[r#"unknown mode "[vizual]""#],
        ..BASE
    },
    Row {
        case: "unknown mode with a control character",
        text: "[\"a\\u001bb\"]\ndelete = [\"d\"]",
        mode: Mode::Visual,
        want: &["d", "<Del>"],
        warnings: &[r#"unknown mode "[a\x1bb]""#],
        ..BASE
    },
    Row {
        case: "unknown mode dotted key",
        text: "vizual.delete = [\"x\"]\nvizual.yank = [\"y\"]",
        mode: Mode::Visual,
        want: &["d", "<Del>"],
        warnings: &[r#"unknown mode "[vizual]""#],
        ..BASE
    },
    Row {
        case: "mode that is not a table",
        text: "normal = [\"x\"]",
        want: &["dd", "<Del>"],
        warnings: &["[normal]: expected a table"],
        ..BASE
    },
    Row {
        case: "28.17 string value",
        text: "[normal]\ndelete = \"dd\"",
        want: &["dd", "<Del>"],
        warnings: &["[normal] delete: expected a list of keys"],
        ..BASE
    },
    Row {
        case: "28.17 mixed list",
        text: "[normal]\ndelete = [\"dd\", 5]",
        want: &["dd", "<Del>"],
        warnings: &["[normal] delete: expected a list of keys"],
        ..BASE
    },
    Row {
        case: "28.18 bad key dropped",
        text: "[normal]\ndelete = [\"dd\", \"Down\"]",
        want: &["dd"],
        warnings: &[
            r#"[normal] delete: "Down" reads as the keys D-o-w-n; write "<Down>""#,
        ],
        ..BASE
    },
    Row {
        case: "28.19 digit start",
        text: "[normal]\ndelete = [\"3d\"]",
        want: &["dd", "<Del>"],
        warnings: &[
            r#"[normal] delete: invalid key "3d": starts with a digit"#,
        ],
        ..BASE
    },
    Row {
        case: "28.21 no config",
        text: "[normal]\ndelete = [\"X\"]",
        no_config: true,
        want: &["dd", "<Del>"],
        ..BASE
    },
    Row {
        case: "28.22 bad leader",
        text: "[normal]\ndelete = [\"<leader>d\"]",
        leader: "gg",
        want: &["<leader>d"],
        warnings: &["config.toml|leader: \"gg\" is not one key"],
        ..BASE
    },
    Row {
        case: "28.40 picker keys",
        text: "[picker]\naccept = [\"o\", \"<CR>\"]",
        mode: Mode::Picker,
        action: Action::Accept,
        want: &["o", "<CR>"],
        ..BASE
    },
    Row {
        case: "28.40 picker quit",
        text: "[picker]\nquit = [\"Q\"]",
        mode: Mode::Picker,
        action: Action::Quit,
        want: &["Q"],
        ..BASE
    },
    Row {
        case: "28.40 help quit",
        text: "[help]\nquit = [\"Q\"]",
        mode: Mode::Help,
        action: Action::Quit,
        want: &["Q"],
        ..BASE
    },
    Row {
        case: "28.40 picker digit",
        text: "[picker]\naccept = [\"3\"]",
        mode: Mode::Picker,
        action: Action::Accept,
        want: &["<CR>"],
        warnings: &[
            r#"[picker] accept: invalid key "3": starts with a digit"#,
        ],
        ..BASE
    },
    Row {
        case: "panel digit",
        text: "[panel]\ntoggle_entry = [\"3\"]",
        mode: Mode::Panel,
        action: Action::ToggleEntry,
        want: &["x"],
        warnings: &[
            r#"[panel] toggle_entry: invalid key "3": starts with a digit"#,
        ],
        ..BASE
    },
    Row {
        case: "28.12 panel leader conflicts with toggle_entry",
        text: "[panel]\nfold = [\"<leader>\"]",
        leader: "x",
        mode: Mode::Panel,
        action: Action::ToggleEntry,
        warnings: &[
            r#"[panel] "<leader>" is bound to toggle_entry and fold; fold wins"#,
        ],
        ..BASE
    },
    Row {
        case: "insert may start with a digit",
        text: "[insert]\ncommit = [\"3x\"]",
        mode: Mode::Insert,
        action: Action::Commit,
        want: &["3x"],
        ..BASE
    },
    Row {
        case: "28.3 leader binding",
        text: "[normal]\ndelete = [\"<leader>d\"]",
        leader: ",",
        want: &["<leader>d"],
        ..BASE
    },
    Row {
        case: "all keys invalid keeps the default",
        text: "[normal]\ndelete = [\"Down\"]",
        want: &["dd", "<Del>"],
        warnings: &[
            r#"[normal] delete: "Down" reads as the keys D-o-w-n; write "<Down>""#,
        ],
        ..BASE
    },
];

#[test]
fn merge_rows() {
    for row in ROWS {
        let (keymap, warnings) =
            load_text(row.text, row.no_config, row.leader);
        assert_eq!(
            keymap.keys(row.mode, row.action),
            row.want,
            "{}",
            row.case
        );
        let want: Vec<String> = row
            .warnings
            .iter()
            .map(|w| {
                if w.contains('|') {
                    (*w).to_owned()
                } else {
                    keys_warning(w)
                }
            })
            .collect();
        assert_eq!(warnings, want, "{}", row.case);
    }
}

#[test]
fn syntax_error_gives_defaults_and_the_line() {
    let text = "[normal]\ndelete = [\"x\"]\nbad = = 1\n";
    let (keymap, warnings) = load_text(text, false, "<Space>");
    assert_eq!(warnings.len(), 1, "28.20 {warnings:?}");
    assert!(warnings[0].starts_with("keys.toml|line 3:"), "{warnings:?}");
    assert_eq!(
        keymap.keys(Mode::Normal, Action::Delete),
        ["dd", "<Del>"],
        "28.20"
    );
}

#[test]
fn invalid_utf8_gives_defaults_and_one_warning() {
    let (keymap, warnings) = load_text(b"[normal]\n\xff", false, "<Space>");
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("keys.toml|line 2:"), "{warnings:?}");
    assert_eq!(keymap.keys(Mode::Normal, Action::Delete), ["dd", "<Del>"]);
}

#[test]
fn warnings_follow_file_order() {
    let text = "[vizual]\na = [\"x\"]\n[normal]\nfrobnicate = [\"f\"]\n\
                [insert]\nyank = [\"y\"]\n";
    let (_, warnings) = load_text(text, false, "<Space>");
    assert_eq!(
        warnings,
        [
            keys_warning(r#"unknown mode "[vizual]""#),
            keys_warning(r#"[normal] unknown action "frobnicate""#),
            keys_warning(r#"[insert] unknown action "yank""#),
        ]
    );
}

#[test]
fn bindings_of_a_mode_are_unique() {
    let (keymap, _) = load_text("[normal]\nhelp = [\"g\"]", false, "<Space>");
    for mode in Mode::ALL {
        let table: &[Binding] = keymap.table(mode);
        for (i, a) in table.iter().enumerate() {
            assert!(table[..i].iter().all(|b| b.strokes != a.strokes));
        }
    }
}

#[test]
fn leader_reaches_the_bound_keys() {
    let (keymap, warnings) =
        load_text("[normal]\ndelete = [\"<leader>d\"]", false, ",");
    assert_eq!(warnings.len(), 0, "28.3 {warnings:?}");
    let mut m = keymap.matcher(Mode::Normal);
    let comma = super::parse_keys(",", None).unwrap()[0];
    let d = super::parse_keys("d", None).unwrap()[0];
    m.feed(comma);
    let fed = m.feed(d);
    assert_eq!(
        fed.outcome,
        super::Outcome::Matched {
            action: Action::Delete,
            count: 0
        },
        "28.3"
    );
}

/// Binds `delete` to `<leader>d` under `leader` and presses `\` then `d`,
/// which deletes only when the leader is a backslash.
fn backslash_leads(leader: &str) -> super::Outcome {
    let (keymap, _) =
        load_text("[normal]\ndelete = [\"<leader>d\"]", false, leader);
    let mut m = keymap.matcher(Mode::Normal);
    m.feed(super::parse_keys("\\", None).unwrap()[0]);
    m.feed(super::parse_keys("d", None).unwrap()[0]).outcome
}

#[test]
fn the_default_leader_is_a_backslash() {
    let matched = super::Outcome::Matched {
        action: Action::Delete,
        count: 0,
    };
    assert_eq!(backslash_leads(&Config::default().leader), matched);
    // a leader that is not one key falls back to the default
    assert_eq!(backslash_leads("gg"), matched);
}

const RANGE_ROWS: &[(&str, &str, &str)] = &[
    (
        "integer in a list",
        "[normal]\ndelete = [99999999999999999999]\nyank = [\"Y\"]",
        "keys.toml|line 2: 99999999999999999999 is out of range for int64",
    ),
    (
        "integer of an unknown key",
        "[normal]\ndelete = [\"X\"]\nfoo = 99999999999999999999",
        "keys.toml|line 3: 99999999999999999999 is out of range for int64",
    ),
    (
        "integer in an unknown mode",
        "[vizual]\na = { b = [-99999999999999999999] }",
        "keys.toml|line 2: -99999999999999999999 is out of range for int64",
    ),
    (
        "float",
        "[normal]\nf = 1e999",
        "keys.toml|line 2: 1e999 is out of range for float64",
    ),
    (
        "float in a list",
        "[normal]\ndelete = [1e999]",
        "keys.toml|line 2: 1e999 is out of range for float64",
    ),
];

#[test]
fn out_of_range_numbers_give_one_warning_and_the_defaults() {
    for &(case, text, want) in RANGE_ROWS {
        let (keymap, warnings) = load_text(text, false, "<Space>");
        assert_eq!(warnings, [want], "{case}");
        assert_eq!(
            keymap.keys(Mode::Normal, Action::Delete),
            ["dd", "<Del>"],
            "{case}"
        );
        assert_eq!(
            keymap.keys(Mode::Normal, Action::Yank),
            ["yy", "Y"],
            "{case}"
        );
    }
}

#[test]
fn infinite_floats_are_not_out_of_range() {
    let (_, warnings) =
        load_text("[normal]\nf = inf\ng = nan", false, "<Space>");
    assert_eq!(
        warnings,
        [
            keys_warning(r#"[normal] unknown action "f""#),
            keys_warning(r#"[normal] unknown action "g""#)
        ]
    );
}

#[test]
fn an_array_of_tables_warns_once() {
    let (keymap, warnings) = load_text(
        "[[normal]]\ndelete = [\"X\"]\nyank = [\"Y\"]",
        false,
        "<Space>",
    );
    let one = keys_warning("[normal]: expected a table");
    assert_eq!(warnings, [one]);
    assert_eq!(keymap.keys(Mode::Normal, Action::Delete), ["dd", "<Del>"]);
}

#[test]
fn an_empty_array_is_no_table_either() {
    let (keymap, warnings) = load_text("normal = []", false, "<Space>");
    assert_eq!(warnings, [keys_warning("[normal]: expected a table")]);
    assert_eq!(keymap.keys(Mode::Normal, Action::Delete), ["dd", "<Del>"]);
}

#[test]
fn a_motion_is_rebound_or_unbound_in_one_mode_only() {
    for mode in MOVING {
        let name = mode.as_str();
        let text = format!("[{name}]\ngo_top = [\"<F5>\"]\ngo_bottom = []");
        let (keymap, warnings) = load_text(text, false, "<Space>");
        assert_eq!(warnings, [] as [String; 0], "[{name}]");
        assert_eq!(keymap.keys(mode, Action::GoTop), ["<F5>"], "[{name}]");
        assert_eq!(keymap.keys(mode, Action::GoBottom).len(), 0, "[{name}]");
        for other in MOVING
            .into_iter()
            .filter(|&m| m != mode && m != Mode::Detail)
        {
            for action in motions() {
                let want = defaults(other).iter().find(|e| e.0 == action);
                let got = keymap.keys(other, action);
                assert_eq!(
                    got,
                    want.unwrap().1,
                    "[{name}] {action} {other:?}"
                );
            }
        }
    }
}

#[test]
fn the_detail_table_adds_to_the_normal_one() {
    let done = |text: &str| {
        let (keymap, warnings) = load_text(text, false, "<Space>");
        assert_eq!(warnings, Vec::<String>::new(), "{text}");
        keymap
    };
    let k = done("[normal]\ntoggle_complete = [\"X\"]");
    assert_eq!(k.keys(Mode::Detail, Action::ToggleComplete), ["X"]);
    let k = done("[detail]\ntoggle_complete = [\"z\"]");
    assert_eq!(k.keys(Mode::Detail, Action::ToggleComplete), ["z"]);
    assert_eq!(k.keys(Mode::Normal, Action::ToggleComplete), ["x"]);
    let k = done("[detail]\ndelete = []");
    assert_eq!(k.keys(Mode::Detail, Action::Delete).len(), 0);
    assert_eq!(k.keys(Mode::Normal, Action::Delete), ["dd", "<Del>"]);
    let k = done("");
    assert_eq!(k.keys(Mode::Detail, Action::Delete), ["dd", "<Del>"]);
    let (_, warnings) =
        load_text("[detail]\nbogus = [\"z\"]", false, "<Space>");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("[detail]"), "{warnings:?}");
}

#[test]
fn keys_file_seeds_hold() -> io::Result<()> {
    holds("keys_file", 10, keys_property)
}

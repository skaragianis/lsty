use std::{
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::Path,
};

use lsty_core::{config::Config, errs::lossy_path, list::SortField};

use crate::{
    layout::cells,
    model::Model,
    session::keep,
    store::{Folds, Saved, Store, save},
    test_util::{
        alone, click, deps, keys, press, screen, start, started, started_from,
        state_of, workdir,
    },
};

const LIST: &str = "A +work\nB +work.acme\nC +home\n";

fn model_in(dir: &Path, config: Config) -> Model {
    started(deps(dir, config))
}

fn run_line(model: &mut Model, text: &str) {
    press(model, ":");
    press(model, text);
    keys(model, "<CR>");
}

fn text_of(model: &Model) -> String {
    model
        .line
        .as_ref()
        .map_or_default(|l| l.field.text().to_owned())
}

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn history_file(dir: &Path) -> String {
    fs::read_to_string(state_of(dir).join("history.toml")).unwrap_or_default()
}

fn quote_all(lines: &[String]) -> String {
    let quoted: Vec<String> = lines.iter().map(|l| format!("{l:?}")).collect();
    format!("[{}]", quoted.join(", "))
}

#[test]
fn a_repeated_line_is_kept_once_at_the_end() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), alone());
    run_line(&mut model, "sort manual");
    run_line(&mut model, "sort due");
    run_line(&mut model, "sort manual");
    assert_eq!(
        history_file(dir.path()),
        "command = [\"sort due\", \"sort manual\"]\nsearch = []\n"
    );
}

#[test]
fn only_the_newest_two_hundred_lines_stay() {
    let mut lines = Vec::new();
    for i in 0..201 {
        keep(&mut lines, &format!("line {i}"));
    }
    let kept = format!("{lines:?}");
    assert!(!kept.contains("\"line 0\""));
    assert!(kept.contains("\"line 1\""));
    assert!(kept.contains("\"line 200\""));
    assert_eq!(kept.matches("line ").count(), 200);
}

#[test]
fn a_history_read_is_normalised_when_it_is_written_again() {
    let dir = workdir(LIST);
    let mut old: Vec<String> = (0..250).map(|i| format!("l{i}")).collect();
    old.push("l100".to_owned());
    fs::create_dir_all(state_of(dir.path())).unwrap_or_default();
    fs::write(
        state_of(dir.path()).join("history.toml"),
        format!("command = {}\nsearch = []\n", quote_all(&old)),
    )
    .unwrap_or_default();
    let path = state_of(dir.path()).join("history.toml");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let mut model = model_in(dir.path(), alone());
    run_line(&mut model, "sort manual");
    assert_eq!(mode_of(&path), 0o640);
    // A chmod while the screen is open stays, also one that shuts the
    // file to its owner.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o200)).unwrap();
    run_line(&mut model, "sort manual");
    assert_eq!(mode_of(&path), 0o200);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let text = history_file(dir.path());
    assert_eq!(text.matches("\"l").count(), 199);
    assert!(text.contains("\"l100\", \"sort manual\"]"));
    assert!(!text.contains("\"l50\""));
    assert!(text.contains("\"l51\""));
}

const OTHER: &[u8] =
    b"[\"/other/todo.txt\"]\n  projects = [\"x\"]\n  contexts = []\n";

const WRONG: &str = "an entry has the wrong type";

/// Files that cannot be read as `good` (a history or folds file), each
/// with what `good` holds, and the reason shown for each; `wrong` are
/// two such files with an entry of the wrong type.
fn unreadable(good: &[u8], wrong: [&[u8]; 2]) -> [(Vec<u8>, &'static str); 4] {
    [
        ([b"# \xff\n", good].concat(), "not UTF-8"),
        ([good, b"x = ["].concat(), "not valid TOML"),
        (wrong[0].to_vec(), WRONG),
        (wrong[1].to_vec(), WRONG),
    ]
}

/// Puts `data` at `name` in the state folder, checks that the screen
/// opens with no history, runs `act` and checks that the file is as it
/// was and why it was not written is shown once.
fn kept_after(name: &str, data: &[u8], why: &str, act: fn(&mut Model)) {
    let dir = workdir(LIST);
    let path = state_of(dir.path()).join(name);
    fs::create_dir_all(state_of(dir.path())).unwrap_or_default();
    fs::write(&path, data).unwrap_or_default();
    let mut model = model_in(dir.path(), Config::default());
    keys(&mut model, ":<Up>");
    assert_eq!(text_of(&model), "", "{why}");
    keys(&mut model, "<Esc>");
    act(&mut model);
    assert_eq!(fs::read(&path).ok().as_deref(), Some(data), "{why}");
    let want =
        format!("can't save session state: {}: {why}", lossy_path(&path));
    assert_eq!(model.message.text(), Some(want.as_str()));
    model.message.put(None);
    act(&mut model);
    assert_eq!(model.message.text(), None, "{why}");
    assert_eq!(fs::read(&path).ok().as_deref(), Some(data), "{why}");
}

fn search(model: &mut Model) {
    keys(model, "/work<CR>");
}

#[test]
fn a_history_file_that_cannot_be_read_is_kept_and_why_shown_once() {
    let wrong: [&[u8]; 2] = [
        b"command = [1]\nsearch = []\n",
        b"command = []\nsearch = \"x\"\n",
    ];
    for (data, why) in unreadable(b"command = [\"sort due\"]\n", wrong) {
        kept_after("history.toml", &data, why, search);
    }
}

#[test]
fn a_folds_file_that_cannot_be_read_is_kept_and_why_shown_once() {
    let wrong = [
        &[b"t = 1\n", OTHER].concat()[..],
        &[OTHER, b"\n[t]\n  projects = [1]\n"].concat()[..],
    ];
    for (data, why) in unreadable(OTHER, wrong) {
        kept_after("folds.toml", &data, why, fold_work);
    }
}

#[test]
fn a_folder_in_place_of_a_state_file_is_left_and_why_shown() {
    for (name, act) in [
        ("history.toml", search as fn(&mut Model)),
        ("folds.toml", fold_work),
    ] {
        let dir = workdir(LIST);
        let path = state_of(dir.path()).join(name);
        fs::create_dir_all(&path).unwrap_or_default();
        let mut model = model_in(dir.path(), Config::default());
        act(&mut model);
        assert!(path.is_dir(), "{name}");
        let shown = model.message.text().unwrap_or_default();
        let want = format!("{}: is a directory", lossy_path(&path));
        assert!(shown.ends_with(&want), "{shown}");
    }
}

#[test]
fn a_folds_file_without_read_permission_is_kept() {
    let dir = workdir(LIST);
    let path = state_of(dir.path()).join("folds.toml");
    fs::create_dir_all(state_of(dir.path())).unwrap_or_default();
    fs::write(&path, OTHER).unwrap_or_default();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000))
        .unwrap_or_default();
    if fs::read(&path).is_ok() {
        return; // root reads it anyway
    }
    let mut model = model_in(dir.path(), Config::default());
    fold_work(&mut model);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .unwrap_or_default();
    assert_eq!(fs::read(&path).ok().as_deref(), Some(OTHER));
    let shown = model.message.text().unwrap_or_default();
    let want = format!("{}: permission denied", lossy_path(&path));
    assert!(shown.ends_with(&want), "{shown}");
}

#[test]
fn a_failed_save_is_shown_once_and_the_screen_goes_on() {
    let dir = workdir(LIST);
    fs::write(dir.path().join("state"), "a file, not a folder")
        .unwrap_or_default();
    let mut model = model_in(dir.path(), alone());
    run_line(&mut model, "sort manual");
    let shown = model.message.text().unwrap_or_default().to_owned();
    assert!(shown.starts_with("can't save session state: "), "{shown}");
    run_line(&mut model, "sort due");
    assert_eq!(model.message.text(), None);
    assert_eq!(Some(model.sort), SortField::parse("due"));
}

#[test]
fn the_state_folder_is_created_with_mode_0700() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), alone());
    assert!(!state_of(dir.path()).exists());
    run_line(&mut model, "sort manual");
    let mode = fs::metadata(state_of(dir.path()))
        .map_or_default(|m| m.permissions().mode() & 0o777);
    assert_eq!(mode, 0o700);
}

fn fold_work(model: &mut Model) {
    keys(model, "<C-w>3");
    press(model, "jh");
}

#[test]
fn a_name_that_is_gone_is_dropped_from_the_folds_when_written() {
    let dir = workdir(LIST);
    let folds = state_of(dir.path()).join("folds.toml");
    fs::create_dir_all(state_of(dir.path())).unwrap_or_default();
    let key = dir.path().join("todo.txt");
    let key = fs::canonicalize(&key).unwrap_or(key);
    let text = format!(
        "[{:?}]\n  projects = [\"gone\", \"home\"]\n  contexts = []\n\n\
         [\"/other/todo.txt\"]\n  projects = [\"+x\"]\n  contexts = []\n",
        key.display().to_string()
    );
    fs::write(&folds, text).unwrap_or_default();
    fs::set_permissions(&folds, fs::Permissions::from_mode(0o640)).unwrap();
    let mut model = model_in(dir.path(), Config::default());
    fold_work(&mut model);
    assert_eq!(mode_of(&folds), 0o640);
    let after = fs::read_to_string(&folds).unwrap_or_default();
    assert!(!after.contains("gone"), "{after}");
    assert!(after.contains("\"home\", \"work\""), "{after}");
    assert!(after.contains("[\"/other/todo.txt\"]"), "{after}");
}

#[test]
fn the_folds_are_kept_for_each_file() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), Config::default());
    fold_work(&mut model);
    let again = model_in(dir.path(), Config::default());
    assert_eq!(again.panels[0].folded_names(), ["work"]);
    fs::write(dir.path().join("other.txt"), "A +work\n").unwrap_or_default();
    let deps = deps(dir.path(), Config::default());
    let mut s = start(dir.path());
    s.found.todo = dir.path().join("other.txt");
    let other = started_from(s, deps);
    assert_eq!(other.panels[0].folded_names(), Vec::<String>::new());
}

#[test]
fn no_config_does_not_turn_the_history_off() {
    let dir = workdir(LIST);
    let config = Config {
        no_config: true,
        ..alone()
    };
    let mut model = model_in(dir.path(), config.clone());
    run_line(&mut model, "sort due");
    let mut again = model_in(dir.path(), config);
    keys(&mut again, ":<Up>");
    assert_eq!(text_of(&again), "sort due");
}

#[test]
fn history_recall_matches_the_start_of_an_entry_only() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), alone());
    run_line(&mut model, "sort due");
    keys(&mut model, ":due<Up>");
    assert_eq!(text_of(&model), "due");
    keys(&mut model, "<Esc>:so<Up>");
    assert_eq!(text_of(&model), "sort due");
}

#[test]
fn newer_than_the_newest_line_is_no_step() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), alone());
    run_line(&mut model, "sort due");
    keys(&mut model, ":<Down><Up>");
    assert_eq!(text_of(&model), "sort due");
}

#[test]
fn a_todo_file_whose_name_is_not_text_keeps_no_folds() {
    let dir = workdir(LIST);
    let name = dir.path().join(OsStr::from_bytes(b"t\xff.txt"));
    fs::write(&name, LIST).unwrap_or_default();
    let deps = deps(dir.path(), Config::default());
    let mut s = start(dir.path());
    s.found.todo = name;
    let mut model = started_from(s, deps);
    fold_work(&mut model);
    assert!(!state_of(dir.path()).join("folds.toml").exists());
}

#[test]
fn the_prompts_of_tasks_have_no_history() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), alone());
    run_line(&mut model, "sort due");
    keys(&mut model, "gt<Up>");
    assert_eq!(text_of(&model), "");
    keys(&mut model, "x<CR>");
    assert_eq!(
        history_file(dir.path()),
        "command = [\"sort due\"]\nsearch = []\n"
    );
}

#[test]
fn a_filter_text_is_kept_in_the_history_only_when_changed_from_filled_in() {
    let dir = workdir(LIST);
    let mut model = model_in(dir.path(), alone());
    // the panel pick and the typed change each commit a filter text that
    // goes into the history; reopening `/` with no change commits nothing.
    keys(&mut model, "<C-w>3x/<CR>/A<CR>/<CR>");
    assert_eq!(
        history_file(dir.path()),
        "command = []\nsearch = [\"+home\", \"+home A\"]\n"
    );
}

#[test]
fn quoted_lines_and_keys_read_back_as_written() {
    let dir = workdir(LIST);
    let store = Store::new(Some(state_of(dir.path())));
    let line = "say \"hi\" \\ a\tb \u{7f}\u{1b} \u{8}".to_owned();
    let saved = Saved {
        command: vec![line.clone()],
        search: vec![line],
    };
    assert_eq!(store.save_history(&saved), Ok(()));
    assert_eq!(store.history(), Ok(saved));
    let text = history_file(dir.path());
    assert!(text.contains("\\u007f\\u001b \\b"), "{text}");
    let folds = Folds {
        projects: vec!["a \"b\"\t\\".to_owned()],
        contexts: Vec::new(),
    };
    assert_eq!(store.save_folds("/x y/\"t\".txt", folds.clone()), Ok(()));
    assert_eq!(store.folds("/x y/\"t\".txt"), folds);
}

#[test]
fn a_folder_failure_names_the_folder_that_failed() {
    let dir = workdir(LIST);
    let file = dir.path().join("f");
    fs::write(&file, "x").unwrap_or_default();
    let want = format!("{}: not a directory", file.display());
    let store = Store::new(Some(file.clone()));
    assert_eq!(store.save_history(&Saved::default()), Err(want.clone()));
    let store = Store::new(Some(file.join("lsty")));
    assert_eq!(store.save_history(&Saved::default()), Err(want));
    // A name too long for the system fails the same way.
    let long = dir.path().join("x".repeat(300));
    let err = save(&long.join("f.toml"), None, b"").unwrap_err();
    assert!(err.starts_with(&format!("{}: ", long.display())), "{err}");
}

#[test]
fn a_fold_by_the_mouse_is_kept_like_one_by_key() {
    let dir = workdir("A +work @home.desk\nB +work.acme @home.lab\n");
    let mut model = model_in(dir.path(), Config::default());
    // The node of the projects, then the one of the contexts.
    for _ in 0..2 {
        let screen = screen(&model, 80, 24);
        let at = screen.iter().enumerate().find_map(|(y, line)| {
            let before = line.split_once('▾')?.0;
            Some((before.chars().count(), y))
        });
        let Some((x, y)) = at else {
            panic!("no node to fold in {screen:?}");
        };
        click(&mut model, cells(x), cells(y));
    }
    let folds = state_of(dir.path()).join("folds.toml");
    let text = fs::read_to_string(folds).unwrap_or_default();
    assert!(
        text.contains("\"work\"") && text.contains("\"home\""),
        "{text}"
    );
}

#[test]
fn a_linked_file_is_written_through_its_links() {
    let dir = workdir("");
    let real = dir.path().join("kept").join("history.toml");
    fs::create_dir(dir.path().join("kept")).unwrap_or_else(|e| panic!("{e}"));
    let mid = dir.path().join("mid.toml");
    let link = dir.path().join("link.toml");
    std::os::unix::fs::symlink(&real, &mid).unwrap_or_else(|e| panic!("{e}"));
    std::os::unix::fs::symlink("mid.toml", &link)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(save(&link, None, b"x\n"), Ok(()));
    assert!(fs::symlink_metadata(&link).is_ok_and(|m| m.is_symlink()));
    assert!(fs::symlink_metadata(&mid).is_ok_and(|m| m.is_symlink()));
    assert_eq!(fs::read(&real).ok(), Some(b"x\n".to_vec()));
}

#[test]
fn a_chain_of_links_past_the_limit_is_refused_and_left_alone() {
    let dir = workdir("");
    let real = dir.path().join("real.toml");
    let name = |i: usize| dir.path().join(format!("l{i}.toml"));
    std::os::unix::fs::symlink(&real, name(0))
        .unwrap_or_else(|e| panic!("{e}"));
    for i in 1..41 {
        std::os::unix::fs::symlink(name(i - 1), name(i))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    // 41 links to a missing file: one past the limit.
    let err = save(&name(40), None, b"x\n").unwrap_err();
    assert!(err.contains("too many levels"), "{err}");
    assert!(!real.exists());
    for i in 0..=40 {
        assert!(fs::symlink_metadata(name(i)).is_ok_and(|m| m.is_symlink()));
    }
    // 40 links reach the target.
    assert_eq!(save(&name(39), None, b"x\n"), Ok(()));
    assert_eq!(fs::read(&real).ok(), Some(b"x\n".to_vec()));
    assert!(fs::symlink_metadata(name(39)).is_ok_and(|m| m.is_symlink()));
}

fn folded(projects: &[&str], contexts: &[&str]) -> Folds {
    let own = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    Folds {
        projects: own(projects),
        contexts: own(contexts),
    }
}

#[test]
fn saving_no_folds_removes_the_entry_of_the_file() {
    let dir = workdir("");
    let store = Store::new(Some(dir.path().to_path_buf()));
    let result = [
        store.save_folds("a", folded(&["p"], &[])),
        store.save_folds("b", folded(&[], &["c"])),
        store.save_folds("c", folded(&["p"], &[])),
        store.save_folds("a", folded(&[], &[])),
    ];
    assert_eq!(result, [Ok(()), Ok(()), Ok(()), Ok(())]);
    let text = fs::read_to_string(dir.path().join("folds.toml")).unwrap();
    let want = "[b]\n  projects = []\n  contexts = [\"c\"]\n\n\
                [c]\n  projects = [\"p\"]\n  contexts = []\n";
    assert_eq!(text, want);
}

#[test]
fn a_file_name_is_a_bare_key_only_when_it_can_be() {
    for (name, header) in [
        ("plain", "[plain]"),
        ("a-b", "[a-b]"),
        ("a_b", "[a_b]"),
        ("", "[\"\"]"),
        ("a.b", "[\"a.b\"]"),
        ("a b", "[\"a b\"]"),
    ] {
        let dir = workdir("");
        let store = Store::new(Some(dir.path().to_path_buf()));
        assert_eq!(store.save_folds(name, folded(&["p"], &[])), Ok(()));
        let text = fs::read_to_string(dir.path().join("folds.toml")).unwrap();
        assert_eq!(text.lines().next(), Some(header), "{name:?}");
    }
}

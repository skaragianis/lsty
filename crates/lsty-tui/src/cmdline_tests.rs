use std::{fs, path::PathBuf, time::Duration};

use lsty_core::{
    config::{
        self, Config, DetailPosition, Hidden, LineNumbers, find_paths,
        is_option,
    },
    errs::lossy_path,
    list::SortField,
    ops::LIST_CHANGED,
    todotxt::Priority,
};

use crate::{
    focus::Focus,
    layout::cells,
    messages::Tone,
    model::Model,
    msg::{Cmd, Msg},
    output::Output,
    setform::{Form, OPTIONS, Op, parse},
    setshow::{duration_text, value_text},
    test_util::{
        SAMPLE, above, alone, click, deps, keys, model_of, press, reload,
        screen, started, todo_of, workdir, workdir_model,
    },
    visual_tests::LIST,
    words::split_words,
};

/// A line and its words, or `None` for a quote left open.
type Split = (&'static str, Option<&'static [&'static str]>);

const WORDS: &[Split] = &[
    ("", Some(&[])),
    ("   ", Some(&[])),
    ("do 1 2", Some(&["do", "1", "2"])),
    ("do   1", Some(&["do", "1"])),
    (r#"add "Buy milk""#, Some(&["add", "Buy milk"])),
    ("add 'Buy milk'", Some(&["add", "Buy milk"])),
    (r#"add """#, Some(&["add", ""])),
    (r#"a"b c"d"#, Some(&["ab cd"])),
    (r#"add "say \"hi\"""#, Some(&["add", r#"say "hi""#])),
    (r#"add "a\\b""#, Some(&["add", r"a\b"])),
    (r#"add "a\nb""#, Some(&["add", r"a\nb"])),
    (r#"add 'a\b "c"'"#, Some(&["add", r#"a\b "c""#])),
    (r"add a\b", Some(&["add", r"a\b"])),
    (r#"add "open"#, None),
    ("add 'open", None),
    ("ls *", Some(&["ls", "*"])),
    ("a\tb\u{a0}c  d", Some(&["a", "b\u{a0}c", "d"])),
];

#[test]
fn words_are_cut_at_spaces_and_tabs_and_grouped_by_quotes() {
    for (line, want) in WORDS {
        let got = split_words(line);
        let want = want.map(|w| w.iter().map(|s| (*s).to_owned()).collect());
        assert_eq!(got, want, "line {line:?}");
    }
}

/// A word, then the name, the operation and the value it is read as.
type Reading = (&'static str, &'static str, Op, &'static str);

const FORMS: &[Reading] = &[
    ("auto_archive", "auto_archive", Op::On, ""),
    ("noauto_archive", "auto_archive", Op::Off, ""),
    ("nu", "nu", Op::On, ""),
    ("nonu", "nu", Op::Off, ""),
    ("nornu", "rnu", Op::Off, ""),
    ("priority_range=F", "priority_range", Op::Assign, "F"),
    ("hidden_tasks+=blocked", "hidden_tasks", Op::Add, "blocked"),
    ("hidden_tasks-=later", "hidden_tasks", Op::Remove, "later"),
    ("priority_range?", "priority_range", Op::Query, ""),
    ("nofrob", "nofrob", Op::On, ""),
    ("default_priority=", "default_priority", Op::Assign, ""),
    ("nostart_filter", "start_filter", Op::Assign, ""),
    ("lock_timeout=1s=2", "lock_timeout", Op::Assign, "1s=2"),
    ("=5", "=5", Op::On, ""),
];

#[test]
fn a_set_word_is_taken_apart() {
    for (word, name, op, value) in FORMS {
        let want = Form {
            name: (*name).to_owned(),
            op: *op,
            value: (*value).to_owned(),
        };
        assert_eq!(parse(word), want, "word {word:?}");
    }
}

const DURATIONS: &[(Duration, &str)] = &[
    (Duration::from_secs(2), "2s"),
    (Duration::from_secs(10), "10s"),
    (Duration::from_hours(4), "4h"),
    (Duration::from_hours(12), "12h"),
    (Duration::from_mins(10), "10m"),
    (Duration::from_mins(90), "1h30m"),
    (Duration::from_secs(90), "1m30s"),
    (Duration::from_millis(50), "50ms"),
    (Duration::from_millis(1500), "1500ms"),
    (Duration::from_secs(120), "2m"),
];

#[test]
fn a_duration_reads_short() {
    for (d, want) in DURATIONS {
        assert_eq!(duration_text(*d), *want, "{d:?}");
    }
}

fn line(model: &mut Model, text: &str) -> Vec<Cmd> {
    press(model, ":");
    press(model, text);
    keys(model, "<CR>")
}

#[test]
fn the_quit_commands_quit() {
    for text in [
        "q", "q!", "qa", "qa!", "wq", "wq!", "x", "x!", "quit", "quit!",
        "wqa", "wqa!", "xa", "xa!", "qall", "qall!", "quita", "quitall",
        "wqall", "xall", "exit", "exit!", "QUIT!",
    ] {
        let (_dir, mut model) = workdir_model(SAMPLE, alone());
        assert_eq!(line(&mut model, text), vec![Cmd::Quit], "{text}");
    }
}

#[test]
fn only_the_quit_names_take_a_bang() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    assert_eq!(line(&mut model, "w!"), Vec::<Cmd>::new());
    assert!(model.line.is_some(), "w! is not a command");
    line(&mut model, "sort! due");
    assert!(model.line.is_some(), "sort! is not a command");
}

#[test]
fn w_writes_nothing_and_closes_the_line() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    assert_eq!(line(&mut model, "w"), Vec::<Cmd>::new());
    assert!(model.line.is_none());
    assert_eq!(todo_of(dir.path()), SAMPLE);
}

fn status(model: &Model) -> String {
    screen(model, 80, 24).last().cloned().unwrap_or_default()
}

#[test]
fn set_without_an_option_says_it_needs_one() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "set");
    assert!(model.line.is_some());
    assert!(
        above(&model).contains(":set needs an option")
            || status(&model).contains(":set needs an option"),
        "{}",
        status(&model)
    );
    assert!(!status(&model).contains(":set: needs"));
}

#[test]
fn a_set_word_that_is_refused_changes_nothing() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "set auto_archive priority_range=ZZ");
    assert!(!model.deps.config.auto_archive);
    assert!(model.line.is_some());
    assert!(
        status(&model).contains(":set auto_archive"),
        "{}",
        status(&model)
    );
    keys(&mut model, "<C-g>");
    line(&mut model, "set start_filter=Nope");
    assert!(above(&model).contains("start_filter: no filter \"Nope\""));
    assert!(model.derived_filter_entry().is_none());
}

#[test]
fn set_lasts_in_the_session_copy_of_the_options() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(
        &mut model,
        "set auto_archive priority_range=F lock_timeout=3s",
    );
    assert!(model.deps.config.auto_archive);
    assert_eq!(model.deps.config.priority_range.letter(), b'F');
    assert_eq!(model.deps.config.lock_timeout, Duration::from_secs(3));
    line(&mut model, "set lock_timeout?");
    assert!(status(&model).contains("lock_timeout=3s"));
    line(&mut model, "set sort=due");
    assert_eq!(model.sort, SortField::Due);
    line(&mut model, "sort alpha");
    line(&mut model, "set sort?");
    assert!(status(&model).contains("sort=alpha"), "{}", status(&model));
    line(&mut model, "set sort=due");
    assert_eq!(model.sort, SortField::Due);
    line(&mut model, "set sort=size");
    assert!(above(&model).contains("sort: \"size\" is not one of"));
}

/// `:set!` writes what it set: every option, as the value `:set NAME?`
/// shows, reads back from the file it made.
#[test]
fn set_bang_writes_every_option_so_that_it_reads_back() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    let words: Vec<_> = SHOWN.iter().map(|(_, word)| *word).collect();
    line(&mut model, &format!("set! {}", words.join(" ")));
    assert_eq!(model.message.tone, Tone::Notice);
    let file = dir.path().join("config.toml");
    let paths = find_paths(&|_| Some(file.clone().into()), None);
    let (cfg, warnings) = config::load(&paths, dir.path(), false);
    assert_eq!(warnings, Vec::new());
    for (name, word) in SHOWN {
        assert_eq!(value_text(&cfg, name), *word);
    }
}

/// A model whose home config holds `mouse` and whose project config
/// holds `sort`: `:set!` writes the project one, whatever set the option.
fn two_files() -> (tempfile::TempDir, Model, PathBuf, PathBuf) {
    let dir = workdir(SAMPLE);
    let home = dir.path().join("config.toml");
    let project = dir.path().join(".lsty");
    let at = project.join("config.toml");
    fs::create_dir(&project).unwrap();
    fs::write(&home, "# mine\nmouse = true\n").unwrap();
    fs::write(&at, "sort = \"alpha\"\n").unwrap();
    let config = Config {
        project_file: Some(at.clone()),
        ..alone()
    };
    let model = started(deps(dir.path(), config));
    (dir, model, home, at)
}

/// `:set!` leaves the rest of a file as it was and writes every option to
/// the project config, also one only the home file set, and says where;
/// it writes nothing for a query or a refused word.
#[test]
fn set_bang_writes_the_project_file_and_says_where() {
    let (_dir, mut model, home, at) = two_files();
    line(&mut model, "set! nomouse sort=due");
    assert_eq!(
        model.message.text(),
        Some("nomouse sort=due saved to ~/.lsty/config.toml")
    );
    let want = ("# mine\nmouse = true\n", "mouse = false\nsort = \"due\"\n");
    let read = || {
        (
            fs::read_to_string(&home).unwrap(),
            fs::read_to_string(&at).unwrap(),
        )
    };
    assert_eq!(read(), (want.0.into(), want.1.into()));
    for (word, said) in [
        ("list_lines?", "list_lines=3"),
        (
            "list_lines=0 mouse",
            ":set: list_lines: 0 must be 1 or more",
        ),
        ("frob", ":set: unknown option \"frob\""),
        ("list_rows=4", ":set: list_rows is now list_lines"),
    ] {
        line(&mut model, &format!("set! {word}"));
        assert_eq!(read(), (want.0.into(), want.1.into()), "{word}");
        assert_eq!(model.message.text(), Some(said), "{word}");
        keys(&mut model, "<Esc>");
    }
    for (word, saved) in
        [("start_filter=Today", "Today"), ("nostart_filter", "")]
    {
        line(&mut model, &format!("set! {word}"));
        let text = fs::read_to_string(&at).unwrap();
        assert!(
            text.contains(&format!("start_filter = \"{saved}\"")),
            "{text}"
        );
    }
    assert_eq!(fs::read_to_string(&home).unwrap(), want.0);
}

/// An empty project config still takes the options; without one the home
/// config does, and a file that cannot be written is named, the session
/// keeping the change all the same.
#[test]
fn set_bang_falls_back_to_home_and_names_the_file_that_failed() {
    let (_dir, mut model, home, at) = two_files();
    let (h, p) = (lossy_path(&home), lossy_path(&at));
    fs::write(&at, "").unwrap();
    line(&mut model, "set! nomouse");
    assert_eq!(fs::read_to_string(&at).unwrap(), "mouse = false\n");
    assert_eq!(fs::read_to_string(&home).unwrap(), "# mine\nmouse = true\n");
    keys(&mut model, "<Esc>");
    fs::write(&at, "[a\n").unwrap();
    line(&mut model, "set! mouse sort=due");
    let said = format!("can't save mouse,sort: {p}: not valid TOML");
    assert_eq!(model.message.text(), Some(said.as_str()));
    assert_eq!(model.message.tone, Tone::Alert);
    assert_eq!(fs::read_to_string(&at).unwrap(), "[a\n");
    assert_eq!(model.sort, SortField::Due);
    keys(&mut model, "<Esc>");
    model.deps.config.project_file = None;
    line(&mut model, "set! nomouse");
    assert_eq!(model.message.text(), Some("nomouse saved to ~/config.toml"));
    assert_eq!(
        fs::read_to_string(&home).unwrap(),
        "# mine\nmouse = false\n"
    );
    keys(&mut model, "<Esc>");
    fs::write(&home, "[b\n").unwrap();
    line(&mut model, "set! mouse");
    let said = format!("can't save mouse: {h}: not valid TOML");
    assert_eq!(model.message.text(), Some(said.as_str()));
}

#[test]
fn set_bang_without_a_config_lasts_for_the_session() {
    let off = Config {
        no_config: true,
        ..alone()
    };
    let (dir, mut model) = workdir_model(SAMPLE, off);
    line(&mut model, "set! nomouse");
    assert_eq!(model.message.text(), Some("nomouse for this session"));
    assert!(!model.deps.config.mouse);
    assert!(!dir.path().join("config.toml").exists());
}

#[test]
fn the_number_flags_refuse_a_value() {
    for name in ["nu", "rnu"] {
        let (_dir, mut model) = workdir_model(SAMPLE, alone());
        line(&mut model, &format!("set {name}=1"));
        let want = format!(":set: {name}: expected bool");
        assert_eq!(above(&model), want, "{name}");
    }
}

#[test]
fn set_shows_and_hides_the_panels_the_options_name() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "set show_sidebar");
    assert!(model.sidebar_on);
    assert!(model.detail.is_none());
    line(&mut model, "set show_detail noshow_sidebar");
    assert!(!model.sidebar_on);
    assert!(model.detail.is_some());
}

#[test]
fn set_rebuilds_the_list_for_the_options_that_change_it() {
    let todo = "A\nx 2026-09-28 B\nC started:2026-09-29T0700Z owner:me\n";
    let (_dir, mut model) = workdir_model(todo, alone());
    assert_eq!(model.rows.len(), 3);
    line(&mut model, "set hidden_tasks=done");
    assert_eq!(model.rows.len(), 2);
    line(&mut model, "set hidden_tasks=");
    assert_eq!(model.rows.len(), 3);
    assert!(!status(&model).contains("stale"), "{}", status(&model));
    line(&mut model, "set claim_stale_after=1h");
    assert!(status(&model).contains("(1 stale)"), "{}", status(&model));
    line(&mut model, "set start_filter=Doing");
    assert_eq!(model.rows.len(), 1);
    assert!(model.derived_filter_entry().is_some());
    line(&mut model, "set nostart_filter");
    assert_eq!(model.rows.len(), 3);
    assert!(model.derived_filter_entry().is_none());
}

#[test]
fn set_builds_the_rows_again_for_the_days_and_the_ids() {
    let (_dir, mut model) = workdir_model("A id:x due:2026-10-08\n", alone());
    let slot = model.rows[0].date.slot;
    assert_eq!(model.rows[0].id_cell.text, "x");
    line(&mut model, "set upcoming_days=9");
    assert_ne!(model.rows[0].date.slot, slot);
    line(&mut model, "set noshow_ids");
    assert_eq!(model.rows[0].id_cell.text, "");
}

#[test]
fn an_option_of_the_file_that_is_not_runtime_is_refused() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "set leader=x");
    assert!(
        above(&model).contains("leader cannot be set at run time"),
        "{}",
        above(&model)
    );
}

#[test]
fn undo_and_redo_run_from_the_line() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "do 1");
    line(&mut model, "undo");
    assert_eq!(todo_of(dir.path()), SAMPLE);
    line(&mut model, "redo");
    let data = todo_of(dir.path());
    assert!(data.starts_with("x "), "{data}");
    line(&mut model, "do 1");
    let said = (model.message.tone, model.message.text());
    assert_eq!(said, (Tone::Alert, Some("1 is already done")));
}

#[test]
fn nothing_to_undo_closes_the_line_with_a_message() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "undo");
    assert!(model.line.is_none());
    assert!(status(&model).contains("nothing to undo"));
}

#[test]
fn a_read_opens_a_popup_that_scrolls_and_closes() {
    let (_dir, mut model) = workdir_model(
        "A\nB +w\nC +w\nD +w\nE +w\nF +w\nG +w\nH +w\nI +w id:i\n",
        alone(),
    );
    model.update(Msg::Resize(80, 8));
    // the list shows the `+w` tasks, one row up from their lines
    keys(&mut model, "/+w<CR>");
    line(&mut model, "ls");
    assert!(model.output.is_some());
    assert!(model.line.is_none());
    let first = |model: &Model, at: usize| {
        let lines = &model.output.as_ref().map(|o| o.lines.clone());
        lines
            .as_ref()
            .and_then(|l| l.get(at)?.first().map(|s| s.text.to_string()))
    };
    // a task the list does not show is named by its line
    assert_eq!(first(&model, 0).as_deref(), Some("line 1 A"));
    assert_eq!(first(&model, 1).as_deref(), Some("1 B +w"));
    press(&mut model, "j");
    assert_eq!(model.output.as_ref().map(Output::top), Some(1));
    // a click outside it, on the chip of the search, does nothing
    let top = &screen(&model, 80, 8)[0];
    let (before, _) = top.split_once("+w").expect("no +w chip");
    let x = before.chars().count();
    click(&mut model, cells(x), 0);
    assert_eq!(model.chips().len(), 1);
    press(&mut model, "q");
    assert!(model.output.is_none());
    line(&mut model, "show 2");
    assert_eq!(first(&model, 0).as_deref(), Some("2 C +w"));
    press(&mut model, "q");
    // a number past the last row is no task, as is the line it was before
    line(&mut model, "do 9");
    assert_eq!(model.message.text(), Some("no task 9"));
}

/// The text before the word, the word, and what it may become.
type Pool = (&'static str, &'static str, &'static [&'static str]);

const POOLS: &[Pool] = &[
    ("add ", "+", &["+home", "+work"]),
    ("add ", "@", &["@phone"]),
    ("add ", "file:", &["file:notes.md", "file:todo.txt"]),
    ("sort due ", "", &[]),
    ("theme nord ", "", &[]),
    ("add ", "", &[]),
];

#[test]
fn the_line_completes_a_name_that_holds_the_typed_text() {
    let dir = workdir("(A) Call client +work @phone\nBuy milk +home\n");
    let mut model = model_of(dir.path());
    // The range of a recalled line is left alone.
    for (typed, want) in [
        ("add +ork", "add +work"),
        ("theme ord", "theme nord"),
        ("'<,'>add +ork", "'<,'>add +work"),
        ("'<,'>arch", "'<,'>archive"),
        ("   '<,'>arch", "   '<,'>archive"),
    ] {
        press(&mut model, &format!(":{typed}"));
        keys(&mut model, "<Tab>");
        let text = model.line.as_ref().map(|l| l.field.text());
        assert_eq!(text, Some(want), "{typed}");
        keys(&mut model, "<Esc>");
    }
}

#[test]
fn the_line_completes_names_files_and_set_options() {
    let todo: &[u8] = b"(A) Call client +work @phone\n\
        Buy milk +home +caf\xe9 +a\xe2\x80\xa8b\n";
    let dir = workdir(todo);
    fs::write(dir.path().join("notes.md"), "").unwrap();
    let mut model = model_of(dir.path());
    for (before, word, want) in POOLS {
        let got = model.command_pool(word, before);
        assert_eq!(got, *want, "{before}{word}");
    }
    let dotted = model.command_pool("--", "\u{130}d ").into_owned();
    assert_eq!(dotted, model.command_pool("--", "id "));
    assert_ne!(dotted, Vec::<String>::new());
    let set = model.command_pool("", "set ");
    assert!(set.iter().any(|n| n == "auto_archive"), "{set:?}");
    assert!(set.iter().any(|n| n == "noauto_archive"), "{set:?}");
    assert!(!set.iter().any(|n| n == "nolock_timeout"), "{set:?}");
}

#[test]
fn the_line_completes_for_a_prefix_of_a_command() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    for (short, full, word) in [("so", "sort", ""), ("ap", "append", "--")] {
        let pool = model.command_pool(word, &format!("{full} ")).into_owned();
        assert_ne!(pool, Vec::<String>::new(), "{full}");
        assert_eq!(model.command_pool(word, &format!("{short} ")), pool);
    }
    assert_eq!(model.command_pool("+", "s "), Vec::<String>::new());
}

/// An option and what `:set NAME?` says about it.
type Shown = (&'static str, &'static str);

const SHOWN: &[Shown] = &[
    ("nu", "nonu"),
    ("rnu", "nornu"),
    ("show_sidebar", "show_sidebar"),
    ("show_detail", "noshow_detail"),
    ("show_ids", "noshow_ids"),
    ("auto_archive", "auto_archive"),
    ("keep_priority", "keep_priority"),
    ("keep_adding", "keep_adding"),
    ("inherit_project", "noinherit_project"),
    ("inherit_context", "inherit_context"),
    ("mouse", "nomouse"),
    ("include_creation", "noinclude_creation"),
    ("priority_range", "priority_range=F"),
    ("default_priority", "default_priority=B"),
    ("upcoming_days", "upcoming_days=3"),
    ("line_numbers", "line_numbers=off"),
    ("detail_position", "detail_position=bottom"),
    ("sort", "sort=due"),
    ("start_filter", "start_filter=Today"),
    ("claim_stale_after", "claim_stale_after=1h30m"),
    ("lock_timeout", "lock_timeout=1500ms"),
    ("sidebar_min_width", "sidebar_min_width=60"),
    ("detail_min_width", "detail_min_width=90"),
    ("list_lines", "list_lines=4"),
    ("hidden_tasks", "hidden_tasks=later,done"),
];

#[test]
fn set_shows_the_value_of_every_option() {
    let cfg = Config {
        show_sidebar: true,
        show_detail: false,
        show_ids: false,
        list_lines: 4,
        auto_archive: true,
        keep_priority: true,
        keep_adding: true,
        inherit_project: false,
        inherit_context: true,
        mouse: false,
        include_creation: false,
        priority_range: Priority::new(b'F').unwrap(),
        default_priority: Priority::new(b'B'),
        upcoming_days: 3,
        line_numbers: LineNumbers::Off,
        detail_position: DetailPosition::Bottom,
        sort: SortField::Due,
        start_filter: Some("Today".to_owned()),
        claim_stale_after: Duration::from_mins(90),
        lock_timeout: Duration::from_millis(1500),
        sidebar_min_width: 60,
        detail_min_width: 90,
        hidden_tasks: vec![Hidden::Later, Hidden::Done],
        ..Config::default()
    };
    assert!(SHOWN.iter().map(|s| s.0).eq(OPTIONS.iter().map(|o| o.0)));
    for (name, want) in SHOWN {
        assert_eq!(value_text(&cfg, name), *want, "{name}");
    }
    let none = Config {
        default_priority: None,
        hidden_tasks: Vec::new(),
        ..Config::default()
    };
    assert_eq!(value_text(&none, "default_priority"), "default_priority=");
    assert_eq!(value_text(&none, "hidden_tasks"), "hidden_tasks=");
    assert_eq!(value_text(&none, "start_filter"), "start_filter=");
}

#[test]
fn the_line_counts_its_words_as_the_command_reads_them() {
    let dir = workdir("A\n");
    let mut model = model_of(dir.path());
    let sort = model.command_pool("", "sort ").into_owned();
    assert_ne!(sort, Vec::<String>::new());
    assert_eq!(model.command_pool("", "\"sort\" "), sort);
    assert_eq!(model.command_pool("", "add \"open "), Vec::<String>::new());
}

#[test]
fn every_option_of_set_is_an_option_of_the_config() {
    for (name, _) in OPTIONS {
        let alias = name == "nu" || name == "rnu";
        assert!(alias || is_option(name), "{name}");
    }
}

const NUMBERED: &str = "(C) one\n(A) two\n\nthree +p\n(B) four\nx five\n";

/// A numbered list whose view hides the done task.
fn numbered() -> (tempfile::TempDir, Model) {
    let config = Config {
        hidden_tasks: vec![Hidden::Done],
        ..alone()
    };
    workdir_model(NUMBERED, config)
}

fn cursor_nr(model: &Model) -> Option<u32> {
    model.cursor_place().map(|at| at.nr.get())
}

// `:N` goes to place N of the list as drawn, as `NG` does: the rows are
// lines 1, 2, 4 and 5 of the file, and a place past the end is the last.
#[test]
fn a_number_goes_to_that_place_in_the_list() {
    let (_dir, mut model) = numbered();
    model.set_focus(Focus::Projects);
    for (typed, row) in [
        ("3", 2),
        ("  2  ", 1),
        ("004", 3),
        ("0", 0),
        ("9", 3),
        ("99999999999999999999999", 3),
    ] {
        line(&mut model, typed);
        assert_eq!(model.cursor, row, "{typed}");
        assert_eq!(model.focus, Focus::List, "{typed}");
        assert!(model.line.is_none(), "{typed}");
    }
    line(&mut model, "sort priority");
    line(&mut model, "3");
    assert_eq!(cursor_nr(&model), Some(1), "(A) (B) (C) three: place 3");
    line(&mut model, "do 1 --expect nope");
    assert!(model.line.is_some(), "a refused command keeps the prompt");
    let shown = format!("{} {}", above(&model), status(&model));
    assert!(shown.contains("expected \"nope\""), "{shown}");
}

#[test]
fn a_number_with_other_words_is_still_a_command() {
    let (_dir, mut model) = numbered();
    line(&mut model, "4 5");
    assert_eq!(cursor_nr(&model), Some(1));
    assert!(model.line.is_some());
}

// The line and the search prompt take the readline editing keys;
// `<C-d>` on an empty line does nothing and never cancels.
#[test]
fn the_line_and_search_take_readline_editing_keys() {
    let rows = [
        ("<C-h> deletes", "abc<C-h>", ("ab", 2)),
        ("<C-b> goes back", "abc<C-b>", ("abc", 2)),
        ("<C-f> goes forward", "abc<C-b><C-b><C-f>", ("abc", 2)),
        ("<C-a> goes to the start", "abc<C-a>", ("abc", 0)),
        ("<C-e> goes to the end", "abc<C-a><C-e>", ("abc", 3)),
        ("<A-b> goes back a word", "ab cd<A-b>", ("ab cd", 3)),
        ("<C-Left> goes back a word", "ab cd<C-Left>", ("ab cd", 3)),
        ("<A-f> goes forward a word", "ab cd<C-a><A-f>", ("ab cd", 2)),
        ("<C-Right> forward", "ab cd<C-a><C-Right>", ("ab cd", 2)),
        ("<C-d> deletes", "abc<C-a><C-d>", ("bc", 0)),
        ("<C-d> on nothing", "<C-d>", ("", 0)),
        ("<C-k> deletes to the end", "ab cd<A-b><C-k>", ("ab ", 3)),
        ("<A-d> deletes a word", "ab cd<C-a><A-d>", (" cd", 0)),
        ("<A-BS> deletes a word back", "ab cd<A-BS>", ("ab ", 3)),
    ];
    for opener in [":", "/"] {
        for (name, typed, want) in rows {
            let (_dir, mut m) = numbered();
            keys(&mut m, &format!("{opener}{typed}"));
            let field = &m.line.as_ref().expect("the line is open").field;
            assert_eq!(
                (field.text(), field.chars(field.cursor())),
                want,
                "{opener} {name}"
            );
        }
    }
}

#[test]
fn a_line_that_cannot_run_is_refused() {
    let refused = [
        ("s", ":s is ambiguous: set, show, sort, start, stop"),
        ("und", ":und is ambiguous: undep, undo"),
        ("w!", "unknown command \"w!\""),
        ("ZZ", "unknown command \"ZZ\""),
        ("q now", ":quit takes no arguments"),
        ("e other.txt", ":quit takes no arguments"),
        ("w x", ":w takes no arguments"),
        ("undo x", ":undo takes no arguments"),
        ("red 2", ":redo takes no arguments"),
        ("due 1 nope", "not a date: nope — today, tomorrow"),
        ("pri 1 7", "priority 7 is not a letter from A to Z"),
        ("ls --sort=nope", "--sort: \"nope\" is not one of"),
    ];
    for (text, says) in refused {
        let (dir, mut model) = workdir_model(SAMPLE, alone());
        line(&mut model, "prepe 1 a");
        line(&mut model, "prepe 1 b");
        line(&mut model, "undo");
        let before = todo_of(dir.path());
        assert_eq!(line(&mut model, text), Vec::<Cmd>::new(), "{text}");
        assert!(model.line.is_some(), "{text}");
        let shown = above(&model);
        assert!(shown.contains(says), "{text}: {shown}");
        let said = model.message.text().unwrap_or_default();
        let lists = |s: &str| s.matches(" — ").count();
        assert_eq!(lists(said), lists(says), "values once: {said}");
        assert_eq!(todo_of(dir.path()), before, "{text}");
        // A paste takes the message down, as a typed key does.
        model.update(Msg::Paste("x".to_owned()));
        assert!(!above(&model).contains(says), "{text}: paste");
    }
}

#[test]
fn a_unique_prefix_runs_the_command() {
    for text in ["qu", "QU", "qu!", "e"] {
        let (_dir, mut model) = workdir_model(SAMPLE, alone());
        assert_eq!(line(&mut model, text), vec![Cmd::Quit], "{text}");
    }
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "hel");
    assert!(model.output.is_some());
}

#[test]
fn a_unique_prefix_of_an_inline_command_keeps_its_arguments() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    line(&mut model, "prepe 1 front");
    let data = todo_of(dir.path());
    assert!(data.starts_with("(A) front "), "{data}");
}

/// The range of an open command line is the very lines it was typed over:
/// the live selection or the one `'<,'>` names, any of its lines.
#[test]
fn a_range_after_an_outside_edit_says_the_list_changed() {
    let rows = [
        ("jvj:", "", "A\nC\nD\nE\n"),
        ("jvjj:", "", "A\nB\nC more\nD\nE\n"),
        ("jvjj:", "", "A\nB\nC\nD more\nE\n"),
        // An older range does not stand for a live selection.
        ("vj<Esc>jjvj:", "", "A\nB\nC\nD\nE more\n"),
        ("jvjj<Esc>:", "'<,'>", "A\nB more\nC\nD\nE\n"),
        ("jvjj<Esc>:", "'<,'>", "A\nB\nC more\nD\nE\n"),
        ("jvjj<Esc>:", "'<,'>", "A\nB\nC\nD more\nE\n"),
        // A line put between the last selection's tasks before `:`, or
        // one of them taken.
        ("jvj<Esc>", ":'<,'>", "A\nB\nX\nC\nD\nE\n"),
        ("jvjj<Esc>", ":'<,'>", "A\nB\nD\nE\n"),
        // The selection ended by a file without its line.
        ("V:", "", "B\nC\nD\nE\n"),
        ("V<Esc>:", "'<,'>", "B\nC\nD\nE\n"),
    ];
    for (open, range, text) in rows {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        keys(&mut model, open);
        fs::write(dir.path().join("todo.txt"), text)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        press(&mut model, &format!("{range}append z"));
        let kept = range == ":'<,'>";
        let hint = model.answers()(lsty_core::keys::Action::Execute);
        let lit = hint == crate::press::Answer::Applies;
        assert_eq!(lit, !kept, "{open} {text:?}: {hint:?}");
        keys(&mut model, "<CR>");
        assert_eq!(todo_of(dir.path()), text, "{open} {text:?}");
        assert_eq!(model.message.text(), Some(LIST_CHANGED), "{text:?}");
        assert_eq!(model.message.tone, Tone::Alert, "{text:?}");
        assert_eq!(model.line.is_some(), kept, "{text:?}: the line kept");
        assert_eq!(model.visual, None);
    }
    // Without an outside edit, a selection made upwards is recalled with
    // its ends in order.
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "jjvk<Esc>:'<lt>,'>append z<CR>");
    assert_eq!(todo_of(dir.path()), "A\nB z\nC z\nD\nE\n");
}

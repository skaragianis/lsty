use std::{cell::Cell, rc::Rc};

use jiff::Timestamp;
use lsty_core::{
    config::{Config, Filter as ConfigFilter, Hidden},
    errs::{Fail, Notice},
    keys::{Action, Mods, Named, Stroke},
    ops::LIST_CHANGED,
    todotxt::Kind as TermKind,
};
use ratatui::layout::Position;
use tempfile::TempDir;

use crate::{
    connective::{self, Conn, Term},
    field::Field,
    filter::Filter,
    filters::catalog,
    hit::Kind,
    model::Model,
    msg::Msg,
    press::Answer,
    sidebar::{CONTEXTS, FILTERS, PROJECTS},
    test_util::{
        NOW, above, alone, click, cursor_text, deps, expiry, instant, keys,
        load_of, model_of, plain, press, refiltering, reload, screen, settled,
        started, todo_of, workdir, workdir_model,
    },
    watch::Notice as WatchNotice,
};

const LIST: &str = "(A) Call client +work @phone due:2026-09-29\n\
(B) Send Invoice +work.acme @email due:2026-09-27\n\
Buy milk +home t:2026-10-05\n\
x 2026-09-28 Fix bug +work\n";

fn nrs(model: &Model) -> Vec<u32> {
    model.rows.iter().map(|r| r.nr.get()).collect()
}

fn active(model: &Model, panel: usize) -> Option<String> {
    let name = model.panels[panel].active.first()?;
    Some(String::from_utf8_lossy(&name.name).into_owned())
}

#[test]
fn the_view_combines_the_switches_the_name_and_the_search() {
    let (_dir, mut model) = workdir_model(LIST, plain());
    assert_eq!(nrs(&model), [1, 2, 4]);
    model.shows.flip(Hidden::Later);
    model.rebuild();
    assert_eq!(nrs(&model), [1, 2, 3, 4]);
    keys(&mut model, "<C-w>3x");
    assert_eq!(active(&model, PROJECTS).as_deref(), Some("home"));
}

#[test]
fn done_tasks_are_hidden_at_launch_until_the_done_switch_is_on() {
    let (_dir, mut model) = workdir_model(LIST, Config::default());
    assert_eq!(nrs(&model), [1, 2]);
    keys(&mut model, "<C-w>5");
    settled(&mut model, "x");
    assert_eq!(nrs(&model), [1, 2, 4]);
}

#[test]
fn a_project_shows_its_subtree_and_leaving_it_restores_the_rows() {
    let (_dir, mut model) = workdir_model(LIST, plain());
    keys(&mut model, "<C-w>3jx");
    assert_eq!(active(&model, PROJECTS).as_deref(), Some("work"));
    assert_eq!(nrs(&model), [1, 2, 4]);
    keys(&mut model, "xx");
    assert_eq!(active(&model, PROJECTS), None);
    assert_eq!(model.focus, crate::focus::Focus::Projects);
}

/// What a panel key must leave alone: the rows, the switches and the
/// names chosen.
fn state(m: &Model) -> (Vec<u32>, bool, usize) {
    let chosen = [PROJECTS, CONTEXTS, FILTERS]
        .iter()
        .map(|&i| m.panels[i].active.len())
        .sum();
    (nrs(m), m.shows.on(Hidden::Done), chosen)
}

#[test]
fn enter_in_a_panel_goes_to_the_list_and_changes_nothing() {
    for typed in ["<C-w>3", "<C-w>4", "<C-w>5", "<C-w>5G"] {
        let (_dir, mut m) = workdir_model(LIST, plain());
        keys(&mut m, typed);
        let before = state(&m);
        keys(&mut m, "<CR>");
        assert_eq!(m.focus, crate::focus::Focus::List, "{typed}");
        assert_eq!(state(&m), before, "{typed}");
    }
}

#[test]
fn space_leaves_a_panel_entry_as_it_is() {
    for typed in ["<C-w>3", "<C-w>4", "<C-w>5"] {
        let (_dir, mut m) = workdir_model(LIST, plain());
        keys(&mut m, typed);
        let before = state(&m);
        keys(&mut m, "<Space>");
        assert_eq!(state(&m), before, "{typed}");
    }
}

#[test]
fn a_filter_that_asks_for_a_category_shows_it_without_the_switch() {
    let todo = "a t:2026-10-05\nb\n";
    let config = Config {
        start_filter: Some("Snoozed".to_owned()),
        filters: vec![ConfigFilter {
            name: "Snoozed".to_owned(),
            query: "is:later".to_owned(),
        }],
        ..plain()
    };
    let (_dir, model) = workdir_model(todo, config);
    assert_eq!(nrs(&model), [1]);
    assert!(!model.shows.on(Hidden::Later));
}

#[test]
fn a_saved_filter_with_a_built_in_name_takes_its_place() {
    let config = Config {
        start_filter: Some("Today".to_owned()),
        filters: vec![ConfigFilter {
            name: "Today".to_owned(),
            query: "pri:B".to_owned(),
        }],
        ..plain()
    };
    let (_dir, model) = workdir_model(LIST, config);
    assert_eq!(nrs(&model), [2]);
    let names: Vec<_> =
        model.catalog.iter().filter(|e| e.name == "Today").collect();
    assert_eq!(names.len(), 1);
}

#[test]
fn a_filters_entry_is_marked_only_while_all_its_terms_stand() {
    // A saved filter holding a phrase matches by its parsed term, not by
    // splitting the saved text on whitespace: the phrase has a space in
    // it.
    let config = Config {
        filters: vec![ConfigFilter {
            name: "Reach".to_owned(),
            query: "\"call client\"".to_owned(),
        }],
        ..plain()
    };
    let (_dir, mut model) = workdir_model(LIST, config);
    keys(&mut model, "/\"call client\"<CR>");
    assert_eq!(model.derived_filter_entry(), Some(b"Reach".as_slice()));

    // An overlapping built-in: `Upcoming` needs all three of its terms,
    // so typing only one of them (`is:open`, which `Waiting` does not
    // have either) marks no entry.
    let (_dir, mut model) = workdir_model(LIST, plain());
    keys(&mut model, "/is:open<CR>");
    assert_eq!(model.derived_filter_entry(), None);

    // The largest entry that fully stands wins over those whose terms
    // are a subset of it, earlier or later in the list.
    let config = Config {
        filters: vec![
            ConfigFilter {
                name: "Today work".to_owned(),
                query: "due:today|completed:today +work".to_owned(),
            },
            ConfigFilter {
                name: "Work".to_owned(),
                query: "+work".to_owned(),
            },
        ],
        ..plain()
    };
    let (_dir, mut model) = workdir_model(LIST, config);
    keys(&mut model, "/due:today|completed:today +work<CR>");
    assert_eq!(model.derived_filter_entry(), Some(b"Today work".as_slice()));

    // A panel step that reshapes a picked entry's own terms unmarks it:
    // `Urgent`'s `-@email` becomes `-@email|@phone`, which is no longer
    // the term `Urgent` wrote. Picking `Urgent` again then appends it.
    let config = Config {
        filters: vec![ConfigFilter {
            name: "Urgent".to_owned(),
            query: "pri:A|pri:B -@email".to_owned(),
        }],
        ..plain()
    };
    let (_dir, mut model) = workdir_model(LIST, config);
    keys(&mut model, "<C-w>5Gx");
    assert_eq!(model.derived_filter_entry(), Some(b"Urgent".as_slice()));
    assert_eq!(model.search.text(), "pri:A|pri:B -@email");
    keys(&mut model, "<C-w>4jx");
    assert_eq!(model.search.text(), "pri:A|pri:B -@email|@phone");
    assert_eq!(model.derived_filter_entry(), None);
    keys(&mut model, "<C-w>5Gx");
    assert_eq!(
        model.search.text(),
        "pri:A|pri:B -@email|@phone pri:A|pri:B -@email"
    );
    assert_eq!(model.derived_filter_entry(), Some(b"Urgent".as_slice()));
}

#[test]
fn an_unknown_start_filter_is_a_warning_and_no_filter() {
    let config = Config {
        start_filter: Some("Nope".to_owned()),
        ..plain()
    };
    let (_dir, model) = workdir_model(LIST, config);
    assert_eq!(active(&model, FILTERS), None);
    let status = screen(&model, 80, 24).pop().unwrap_or_default();
    assert!(
        status.contains("config.toml: start_filter: no filter \"Nope\""),
        "{status}"
    );
}

#[test]
fn the_search_narrows_while_typing_and_enter_keeps_it() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/inv");
    assert_eq!(nrs(&model), [2]);
    assert_eq!(model.mode().as_str(), "command");
    keys(&mut model, "<CR>");
    assert_eq!(model.mode().as_str(), "normal");
    assert_eq!(nrs(&model), [2]);
    let top = screen(&model, 80, 24)[0].clone();
    assert!(top.starts_with("┌[1]─inv─"), "{top}");
}

#[test]
fn escape_or_c_g_goes_back_to_the_search_that_was_kept() {
    for cancel in ["<Esc>", "<C-g>"] {
        let (_dir, mut model) = workdir_model(LIST, alone());
        keys(&mut model, "/inv<CR>/zzz");
        assert_eq!(nrs(&model), [] as [u32; 0], "{cancel}");
        keys(&mut model, cancel);
        assert_eq!(model.search.text(), "inv", "{cancel}");
        assert_eq!(nrs(&model), [2], "{cancel}");
        keys(&mut model, "/<C-u><CR>");
        assert_eq!(model.search.text(), "", "{cancel}");
        assert_eq!(nrs(&model), [1, 2, 4], "{cancel}");
    }
}

#[test]
fn the_search_is_smartcase_text_and_a_plus_word_a_project() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/Inv");
    assert_eq!(nrs(&model), [2]);
    press(&mut model, "OICE");
    assert_eq!(nrs(&model), [] as [u32; 0]);
    keys(&mut model, "<C-u>+wor");
    assert_eq!(nrs(&model), [] as [u32; 0]);
    keys(&mut model, "<C-u>\"+wor\" invoice|bug");
    assert_eq!(nrs(&model), [2, 4]);
}

#[test]
fn enter_keeps_the_typed_filter_text_verbatim() {
    let (_dir, mut model) = home_and_phone();
    assert_eq!(nrs(&model), [] as [u32; 0]);
    keys(&mut model, "/<C-u>+work @phone");
    assert_eq!(nrs(&model), [1]);
    assert_eq!(chip_texts(&model), ["+work", "@phone"]);
    keys(&mut model, "<CR>");
    assert_eq!(nrs(&model), [1]);
    assert_eq!(model.search.text(), "+work @phone");
}

#[test]
fn every_term_stays_in_the_filter_text_and_the_panels_mark_what_it_holds() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    let typed = "-@phone|@email -+gone +work|@phone bug";
    keys(&mut model, &format!("/{typed}"));
    let typing = nrs(&model);
    assert_eq!(typing, [4]);
    keys(&mut model, "<CR>");
    assert_eq!(nrs(&model), typing);
    let term = |name: &str, conn| Term {
        name: name.into(),
        conn,
    };
    assert_eq!(
        model.panels[CONTEXTS].active,
        [term("phone", Conn::Not), term("email", Conn::Or)]
    );
    // a mixed-kind term (`+work|@phone`) names no panel at all, and
    // `gone` has no entry in the Projects panel to mark.
    assert_eq!(model.panels[PROJECTS].active, []);
    assert_eq!(model.search.text(), typed);
    assert_eq!(
        chip_texts(&model),
        ["-@phone|@email", "-+gone", "+work|@phone", "bug"]
    );
    keys(&mut model, "/");
    assert_eq!(
        model.line.as_ref().map(|l| l.field.text()),
        Some(&*format!("{typed} "))
    );
}

#[test]
fn a_name_repeated_in_the_text_marks_more_than_once() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/+work|+home +work +work.acme<CR>");
    let active = &model.panels[PROJECTS].active;
    assert_eq!(connective::mark(active, b"work"), Some("="));
    assert_eq!(connective::mark(active, b"home"), Some("|"));
    assert_eq!(connective::mark(active, b"work.acme"), Some("&"));
    assert_eq!(model.search.text(), "+work|+home +work +work.acme");
}

// A name the filter language cannot spell on its own (a `|`, a `"`, or a
// byte that is not UTF-8) still filters by that exact name: a panel pick
// and `/` completion write it quoted, and marking the picked entry again
// negates it, then takes it out.
#[test]
fn a_name_the_filter_language_cannot_spell_filters_as_it_is() {
    const FILE: &[u8] =
        b"X +a|b\nY +a\nZ +b\nW +a\"b\nV +caf\xe9\nU +caf\xe8\n";
    // The project panel lists names in byte order: a, a"b, a|b, b, caf
    // (\xe8), caf (\xe9). `nav` steps the cursor down from the first
    // entry to the one named.
    const CASES: [(&str, &str, u32); 3] = [
        ("jj", "+\"a|b\"", 1),
        ("j", "+\"a\\\"b\"", 4),
        ("jjjjj", "+\"caf\\xe9\"", 5),
    ];
    for (nav, want, row) in CASES {
        let dir = workdir(FILE);
        let mut model = model_of(dir.path());
        settled(&mut model, &format!("<C-w>3{nav}x"));
        assert_eq!(model.search.text(), want, "{want}");
        assert_eq!(nrs(&model), [row], "{want}");
        settled(&mut model, "x");
        assert_eq!(model.search.text(), format!("-{want}"), "{want}");
        settled(&mut model, "x");
        assert_eq!(model.search.text(), "", "{want}");
        assert_eq!(nrs(&model), [1, 2, 3, 4, 5, 6], "{want}");
    }
    // Two names that read alike, apart from a byte, complete each to
    // itself.
    let dir = workdir(FILE);
    let mut model = model_of(dir.path());
    for (typed, want, row) in [
        ("/+caf<Tab>", "+\"caf\\xe8\"", 6),
        ("<Tab>", "+\"caf\\xe9\"", 5),
    ] {
        keys(&mut model, typed);
        assert_eq!(model.effective_filter().text(), want, "{typed}");
        assert_eq!(nrs(&model), [row], "{typed}");
    }
}

#[test]
fn enter_on_a_search_that_does_not_parse_does_nothing() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/inv -");
    assert_eq!(nrs(&model), [2]);
    assert_eq!(chip_texts(&model), ["inv"]);
    let shown = above(&model);
    assert!(
        shown.starts_with("filter: \"-\" negates nothing"),
        "{shown}"
    );
    // A message that comes now waits under the error, and shows when it goes.
    let down = std::io::Error::other("gone");
    model.update(Msg::Notice(WatchNotice::Failed(Fail::of(&down))));
    assert!(above(&model).starts_with("filter:"));
    keys(&mut model, "<BS>");
    assert!(above(&model).contains("can't watch"));
    keys(&mut model, "-");
    keys(&mut model, "<CR>");
    assert_eq!(model.mode().as_str(), "command");
    assert_eq!(model.search.text(), "");
    keys(&mut model, "x<BS><BS><CR>");
    assert_eq!(model.search.text(), "inv");
    // Closing the line puts a message that waited on the status line, with
    // its timer.
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/inv -");
    model.update(Msg::Notice(WatchNotice::Failed(Fail::of(&down))));
    assert!(expiry(&keys(&mut model, "<Esc>")).is_some());
}

#[test]
fn a_recalled_filter_text_is_committed_again() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/+work bug<CR>");
    assert_eq!(model.search.text(), "+work bug");
    keys(&mut model, "<C-l>");
    assert_eq!(model.search.text(), "");
    assert_eq!(model.panels[PROJECTS].active, []);
    keys(&mut model, "/<Up>");
    keys(&mut model, "<CR>");
    assert_eq!(
        model.panels[PROJECTS].active,
        [Term {
            name: b"work".to_vec(),
            conn: Conn::And
        }]
    );
    assert_eq!(model.search.text(), "+work bug");
    assert_eq!(nrs(&model), [4]);
}

/// A list filtered by `+home @phone`, with nothing yet to undo.
fn home_and_phone() -> (TempDir, Model) {
    let (dir, mut model) = workdir_model(LIST, alone());
    model.search = Filter::parse("+home @phone").unwrap();
    model.refresh();
    (dir, model)
}

#[test]
fn the_filter_text_stays_as_typed_and_undo_takes_it_all_back() {
    const SHAPES: [&str; 8] = [
        "+home",
        "-+work|+home",
        "-+home +work|+work.acme",
        "+work|+home -+work.acme",
        "-@phone +work|+home",
        "@phone|@email +work",
        "-+\"a|b\"",
        "+x|+\"a|b\"",
    ];
    for typed in SHAPES {
        let (_dir, mut model) = workdir_model(LIST, alone());
        keys(&mut model, &format!("/{typed}<CR>"));
        assert_eq!(model.search.text(), typed, "{typed}");
        keys(&mut model, "/");
        let line = model.line.as_ref().map(|l| l.field.text());
        assert_eq!(line, Some(&*format!("{typed} ")), "{typed}");
        keys(&mut model, "<CR>");
        assert_eq!(model.search.text(), typed, "{typed}");
        keys(&mut model, "<Esc>");
        assert_eq!(model.search.text(), "", "{typed}");
    }
}

#[test]
fn escape_takes_back_the_last_committed_filter_text() {
    for rest in ["milk", ""] {
        let (_dir, mut model) = home_and_phone();
        keys(&mut model, &format!("/<C-u>+work {rest}<CR>"));
        assert_eq!(
            model.search.text(),
            format!("+work {rest}").trim(),
            "{rest}"
        );
        keys(&mut model, "<Esc>");
        assert_eq!(model.search.text(), "+home @phone", "{rest}");
    }
}

#[test]
fn star_filters_to_the_cursor_tasks_projects_and_contexts() {
    let text = "A +foo\nB +foo @ctx\nC +bar\nTwice +foo +foo\n";
    let (_dir, mut model) = workdir_model(text, alone());
    keys(&mut model, "/+foo<CR>"); // a filter text already there, to replace
    assert_eq!(nrs(&model), [1, 2, 4]);
    press(&mut model, "j"); // cursor to B

    press(&mut model, "*");
    assert_eq!(model.search.text(), "+foo @ctx");
    // The list narrows to B alone: A has no `@ctx`.
    assert_eq!(nrs(&model), [2]);
    // The cursor stays on the task: the same line under it, not nr1.
    assert_eq!(cursor_text(&model), "B +foo @ctx");

    // One filter change: `<Esc>` takes only it back.
    keys(&mut model, "<Esc>");
    assert_eq!(model.search.text(), "+foo");

    // `/` then `<Up>` finds it in the history.
    keys(&mut model, "/<Up>");
    keys(&mut model, "<CR>");
    assert_eq!(model.search.text(), "+foo @ctx");

    // A repeated project is written once, not as often as it is on the
    // task (todo id:2q2d): `gc` clears the filter, `G` goes to the last
    // row, Twice.
    press(&mut model, "gcG*");
    assert_eq!(model.search.text(), "+foo");

    // No project or context on the cursor task: dim, with a reason.
    let (_dir2, mut none) = workdir_model("D\n", alone());
    press(&mut none, "*");
    assert_eq!(
        none.message.text(),
        Some("no projects or contexts to filter by")
    );
    assert_eq!(none.search.text(), "");
}

#[test]
fn a_panel_pick_after_a_search_is_its_own_undo_step() {
    let (_dir, mut model) = home_and_phone();
    keys(&mut model, "/<C-u>+work milk<CR>");
    assert_eq!(model.search.text(), "+work milk");
    keys(&mut model, "<C-w>3x");
    assert_ne!(model.search.text(), "+work milk");
    keys(&mut model, "<C-l>");
    assert_eq!(model.search.text(), "+work milk");
    keys(&mut model, "<C-l>");
    assert_eq!(model.search.text(), "+home @phone");
}

#[test]
fn undo_after_gc_brings_the_filter_back() {
    let (_dir, mut model) = home_and_phone();
    keys(&mut model, "/<C-u>+work milk<CR>gc");
    assert_eq!(model.search.text(), "");
    keys(&mut model, "<Esc>");
    assert_eq!(model.search.text(), "+work milk");

    // With no filter on, `gc` only says so.
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "gc");
    assert_eq!(model.message.text(), Some("no filters to clear"));
    assert_eq!(model.search.text(), "");
}

#[test]
fn undo_steps_back_through_each_filter_change_in_turn() {
    let (_dir, mut model) = home_and_phone();
    keys(&mut model, "/<C-u>+work<CR>/@email<CR>");
    assert_eq!(model.search.text(), "+work @email");
    keys(&mut model, "<Esc>");
    assert_eq!(model.search.text(), "+work");
    keys(&mut model, "<Esc>");
    assert_eq!(model.search.text(), "+home @phone");
    // Undo keeps the last 100 steps: with 100 held, one more change drops
    // the oldest, and undoing past the rest stops at the oldest still held.
    model.filter_undo = (0..100)
        .map(|n| Filter::parse(&format!("+f{n}")).unwrap())
        .collect();
    keys(&mut model, "/<C-u>+x<CR>");
    keys(&mut model, &"<Esc>".repeat(101));
    let top = screen(&model, 80, 24)[0].clone();
    assert!(top.starts_with("┌[1]─+f1─"), "{top}");
}

#[test]
fn a_state_in_the_search_lifts_its_hide_rule() {
    let (_dir, mut model) = workdir_model(LIST, Config::default());
    assert_eq!(nrs(&model), [1, 2]);
    keys(&mut model, "/is:done");
    assert_eq!(nrs(&model), [4]);
    keys(&mut model, "<CR>");
    assert_eq!(nrs(&model), [4]);
    assert!(!model.shows.on(Hidden::Done));
    keys(&mut model, "/<C-u>-is:done|is:later<CR>");
    assert_eq!(nrs(&model), [1, 2]);
}

#[test]
fn a_search_from_a_panel_returns_to_that_panel() {
    let (_dir, mut model) = workdir_model(LIST, plain());
    keys(&mut model, "<C-w>3/call<CR>");
    assert_eq!(model.focus, crate::focus::Focus::Projects);
    assert_eq!(nrs(&model), [1]);
}

#[test]
fn escape_drops_a_count_or_prefix_before_it_undoes_the_filter() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/call<CR>");
    assert_eq!(nrs(&model), [1]);
    for pending in ["2", "g", "d", "2g"] {
        keys(&mut model, pending);
        keys(&mut model, "<Esc>");
        assert_eq!(nrs(&model), [1], "{pending} <Esc> drops the pending");
    }
    keys(&mut model, "<Esc>");
    assert_eq!(nrs(&model), [1, 2, 4]);
    keys(&mut model, "/call<CR>");
    keys(&mut model, "<C-c>");
    assert_eq!(nrs(&model), [1, 2, 4]);
}

#[test]
fn the_cursor_stays_on_its_task_or_moves_to_the_next_row() {
    let todo = "a +x\nb +y\nc +x\nd +y\n";
    let (_dir, mut model) = workdir_model(todo, alone());
    keys(&mut model, "j");
    model.search = Filter::parse("+x").unwrap();
    model.rebuild();
    assert_eq!(nrs(&model), [1, 3]);
    assert_eq!(
        model.rows[model.cursor].nr.get(),
        3,
        "next row after line 2"
    );
    model.search = Filter::parse("+y").unwrap();
    model.rebuild();
    assert_eq!(model.rows[model.cursor].nr.get(), 4);
    keys(&mut model, "G");
    model.search = Filter::parse("+x").unwrap();
    model.rebuild();
    assert_eq!(
        model.rows[model.cursor].nr.get(),
        3,
        "last row when none after"
    );
}

#[test]
fn an_active_name_that_leaves_the_file_leaves_the_panel_with_its_filter() {
    for (panel, sigil, name, drawn, before, after) in [
        (PROJECTS, "+", "x.y", "+x", "a +w\nb +x.y\n", "a +w\nb\n"),
        (CONTEXTS, "@", "bug", "@bug", "a @w\nb @bug\n", "a @w\nb\n"),
    ] {
        let (dir, mut model) = workdir_model(before, plain());
        model.search = Filter::parse(&format!("{sigil}{name}")).unwrap();
        model.rebuild();
        assert_eq!(model.rows.len(), 1);
        std::fs::write(dir.path().join("todo.txt"), after)
            .unwrap_or_else(|e| panic!("{e}"));
        reload(&mut model);
        assert_eq!(active(&model, panel), None);
        assert_eq!(model.rows.len(), 2);
        let text = screen(&model, 80, 24).join("\n");
        assert!(!text.contains(drawn) && !text.contains("0/0"), "{text}");
        assert_eq!(model.search.text(), "", "{name}");
        keys(&mut model, "<Esc>");
        assert_eq!(model.search.text(), format!("{sigil}{name}"), "{name}");
    }
}

#[test]
fn the_counts_do_not_follow_the_filters() {
    let (_dir, mut model) = workdir_model(LIST, plain());
    let side = |m: &Model| {
        screen(m, 80, 24)[1..4]
            .iter()
            .map(|l| l.chars().take(14).collect::<String>())
            .collect::<Vec<_>>()
    };
    let before = side(&model);
    keys(&mut model, "/call<CR>");
    assert_eq!(side(&model), before);
}

#[test]
fn the_prompt_has_a_text_cursor() {
    let (_dir, mut model) = workdir_model(LIST, alone());
    assert_eq!(model.cursor_at(), None);
    keys(&mut model, "/ab");
    // " C " (3), a space, then "/ab".
    assert_eq!(model.cursor_at(), Some((3 + 1 + 3, 23)));
}

fn field(text: &str) -> Field {
    Field::new(text)
}

#[test]
fn the_field_edits_like_a_command_line() {
    let mut f = field("foo bar");
    f.act(Action::DeleteWordBack);
    assert_eq!(f.text(), "foo ");
    f.typed(Stroke::char('x'));
    f.act(Action::LineStart);
    f.typed(Stroke::char('y'));
    f.act(Action::CursorRight);
    f.typed(Stroke::named(Named::Del));
    assert_eq!(f.text(), "yfo x");
    f.act(Action::LineEnd);
    f.act(Action::CursorLeft);
    f.typed(Stroke::named(Named::Bs));
    assert_eq!(f.text(), "yfox");
    f.act(Action::DeleteToStart);
    assert_eq!(f.text(), "x");
}

#[test]
fn control_keys_are_not_text() {
    let mut f = field("");
    f.typed(Stroke::char('\u{1b}'));
    f.typed(Stroke::char('a').with_mods(Mods::CTRL));
    assert_eq!(f.text(), "");
}

fn two_names(tasks: usize) -> String {
    let lines: Vec<String> = (1..=tasks)
        .map(|i| {
            let name = if i % 2 == 0 { "b" } else { "a" };
            format!("Task {i:03} +{name}\n")
        })
        .collect();
    lines.concat()
}

fn first_task(model: &Model) -> String {
    let lines = screen(model, 130, 30);
    lines[1].clone()
}

/// A filter keeps the top of the view and moves it only as far as the
/// cursor needs.
#[test]
fn a_filter_moves_the_view_by_the_least_step() {
    let (_dir, mut model) = workdir_model(&two_names(100), alone());
    model.update(Msg::Resize(130, 30));
    keys(&mut model, "60j20k");
    assert_eq!(model.rows[model.cursor].nr.get(), 41);
    let top = model.top;
    model.search = Filter::parse("+a").unwrap();
    model.refresh();
    assert_eq!(model.rows[model.cursor].nr.get(), 41);
    assert_eq!(model.cursor, 20);
    assert!(model.top < top);
    assert_eq!(model.top, 20);
    assert!(
        first_task(&model).contains("Task 041"),
        "{}",
        first_task(&model)
    );
}

/// A search narrows the same way.
#[test]
fn a_search_moves_the_view_by_the_least_step() {
    let (_dir, mut model) = workdir_model(&two_names(100), alone());
    model.update(Msg::Resize(130, 30));
    keys(&mut model, "60j20k/+a");
    assert_eq!(model.rows[model.cursor].nr.get(), 41);
    assert!(
        first_task(&model).contains("Task 041"),
        "{}",
        first_task(&model)
    );
}

#[test]
fn backspace_and_delete_ignore_the_modifiers() {
    let mut f = field("abc");
    let bs = Stroke::named(Named::Bs);
    f.typed(bs.with_mods(Mods::ALT));
    f.typed(bs.with_mods(Mods::CTRL));
    assert_eq!(f.text(), "a");
}

#[test]
fn a_filter_that_asks_for_archived_tasks_lists_them() {
    let dir = workdir("");
    std::fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old task\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let config = Config {
        start_filter: Some("Arch".to_owned()),
        filters: vec![ConfigFilter {
            name: "Arch".to_owned(),
            query: "is:archived +nothing".to_owned(),
        }],
        ..alone()
    };
    let mut model = started(deps(dir.path(), config));
    let text = screen(&model, 80, 24).join("\n");
    assert!(text.contains("nothing matches"), "{text}");
    keys(&mut model, "/<C-u>is:archived +nothing<CR>");
    let text = screen(&model, 80, 24).join("\n");
    assert!(text.contains("nothing matches"), "{text}");
}

const SPREAD: &str = "A +p @a\nB +p @b\nC +q @a @b\nD +q @c\nE +r\n";

fn chip_texts(model: &Model) -> Vec<String> {
    model
        .chips()
        .into_iter()
        .map(|c| c.text.to_owned())
        .collect()
}

// Each case: the keys in the Contexts panel (the cursor starts on `@a`),
// the chip line, and the rows the list holds.
#[test]
fn x_steps_contexts_through_the_connectives_and_the_list_follows() {
    let cases = [
        ("x", "@a", vec![1, 3]),
        ("xx", "-@a", vec![2, 4, 5]),
        ("xxx", "", vec![1, 2, 3, 4, 5]),
        ("xjx", "@a|@b", vec![1, 2, 3]),
        ("xjxx", "@a @b", vec![3]),
        ("xjxxx", "@a -@b", vec![1]),
        ("xxjx", "-@a|@b", vec![4, 5]),
        ("xjxxxx", "@a", vec![1, 3]),
        ("jjx", "@c", vec![4]),
        ("xjjx", "@a|@c", vec![1, 3, 4]),
    ];
    for (steps, chips, rows) in cases {
        let (_dir, mut model) = workdir_model(SPREAD, plain());
        settled(&mut model, &format!("<C-w>4{steps}"));
        assert_eq!(nrs(&model), rows, "{steps}");
        assert_eq!(chip_texts(&model).join(" "), chips, "{steps}");
    }
}

#[test]
fn the_two_panels_join_with_a_space() {
    let (_dir, mut model) = workdir_model(SPREAD, plain());
    settled(&mut model, "<C-w>3jx<C-w>4jjx");
    assert_eq!(chip_texts(&model), ["+q", "@c"]);
    assert_eq!(nrs(&model), [4]);
    keys(&mut model, "<C-w>3xx");
    assert_eq!(chip_texts(&model), ["@c"]);
}

#[test]
fn the_list_holds_what_the_connectives_say() {
    let (_dir, mut model) = workdir_model(SPREAD, plain());
    let with = |conns: &[(&str, Conn)]| -> Vec<Term> {
        conns
            .iter()
            .map(|&(name, conn)| Term {
                name: name.into(),
                conn,
            })
            .collect()
    };
    let cases = [
        (with(&[("a", Conn::Not), ("b", Conn::Or)]), vec![4, 5]),
        (with(&[("b", Conn::Not)]), vec![1, 4, 5]),
        (with(&[("a", Conn::And), ("b", Conn::Or)]), vec![1, 2, 3]),
    ];
    for (active, rows) in cases {
        let terms = connective::terms(TermKind::Context, &active);
        model.search = Filter::default().splice(&[], terms);
        model.reshow();
        assert_eq!(nrs(&model), rows);
    }
}

#[test]
fn the_order_of_the_chips_is_the_order_the_names_were_chosen() {
    let (_dir, mut model) = workdir_model(SPREAD, plain());
    keys(&mut model, "<C-w>4jjxkxkx");
    assert_eq!(chip_texts(&model), ["@c|@b|@a"]);
    keys(&mut model, "x");
    assert_eq!(chip_texts(&model), ["@c|@b", "@a"]);
}

#[test]
fn a_chip_click_clears_its_whole_term() {
    let (_dir, mut model) = workdir_model(SPREAD, plain());
    keys(&mut model, "<C-w>4xjxjxx");
    assert_eq!(chip_texts(&model), ["@a|@b", "@c"]);
    model.drop_filter_term(0);
    assert_eq!(chip_texts(&model), ["@c"]);
    assert_eq!(model.panels[CONTEXTS].active[0].conn, Conn::And);
}

// A panel step changes the marks and the chip line at once and the rows
// 50 ms after the last step, whatever came between.
#[test]
fn the_list_follows_the_last_of_several_panel_steps() {
    let (_dir, mut model) = workdir_model(SPREAD, plain());
    let mut timers = Vec::new();
    for key in ["<C-w>4", "x", "x"] {
        timers.extend(refiltering(&keys(&mut model, key)));
    }
    assert_eq!(timers.len(), 2);
    assert_eq!(chip_texts(&model), ["-@a"]);
    assert_eq!(nrs(&model).len(), 5);
    model.update(timers.remove(0));
    assert_eq!(nrs(&model).len(), 5);
    model.update(timers.remove(0));
    assert_eq!(nrs(&model).len(), 3);
    assert!(!model.refilter.owed);
}

// Any other key leaves the rows as drawn for the timer.
#[test]
fn only_the_timer_refilters() {
    for key in ["<CR>", "/", "j", "2", "d"] {
        let (_dir, mut model) = workdir_model(SPREAD, plain());
        let step = keys(&mut model, "<C-w>4x");
        keys(&mut model, key);
        assert_eq!(nrs(&model), [1, 2, 3, 4, 5], "{key}");
        model.update(refiltering(&step).unwrap_or_else(|| panic!("no timer")));
        assert_eq!(nrs(&model).len(), 2, "{key}");
        assert!(model.unseen, "{key}");
    }
}

// A `:'<,'>` line open over a selection the timer then hides a task of
// refuses to write, says to look again and closes.
#[test]
fn the_timer_hiding_a_task_of_the_range_refuses_the_line() {
    let (dir, mut model) = workdir_model(SPREAD, plain());
    keys(&mut model, "jvj<Esc><C-w>4x<C-w>1:");
    press(&mut model, "'<,'>append z");
    assert_eq!(nrs(&model), [1, 2, 3, 4, 5]);
    model.flush_refilter();
    assert_eq!(nrs(&model), [1, 3]);
    assert_eq!(model.answers()(Action::Execute), Answer::Applies);
    keys(&mut model, "<CR>");
    assert_eq!(model.message.text(), Some(LIST_CHANGED));
    assert_eq!(todo_of(dir.path()), SPREAD);
    assert!(model.line.is_none());
}

/// The list shows `+gone` alone, and the click brings in the rest.
const BY_GONE: &str = "<C-w>3x|<C-w>1";
/// The list shows `+keep` alone, and the click brings in the rest.
const BY_KEEP: &str = "<C-w>3jx|<C-w>1";

const HIDING: &str = "Alpha +keep\nBravo +gone dep:z\nFree +keep\n\
    Charlie +gone\nDelta +keep\nEcho +keep\nZed +gone id:z\n";

/// A model of `HIDING` with the cursor taken by `to`, which each part of is
/// settled before the next.
fn hiding_at(to: &str) -> (TempDir, Model) {
    let config = Config {
        show_sidebar: true,
        ..plain()
    };
    let (dir, mut model) = workdir_model(HIDING, config);
    model.update(Msg::Resize(100, 30));
    for part in to.split('|').filter(|part| !part.is_empty()) {
        settled(&mut model, part);
    }
    (dir, model)
}

/// A click on the `+keep` entry, which owes a refilter: the timer for it.
fn click_keep(model: &mut Model) -> Msg {
    let at = (0..30)
        .map(|y| Position::new(3, y))
        .filter(|&at| model.hit(at).kind == Kind::Entry)
        .nth(1)
        .unwrap_or_default();
    refiltering(&click(model, at.x, at.y))
        .unwrap_or_else(|| panic!("no timer"))
}

/// The cursor goes by `to`, a click on the `+keep` entry leaves it to show,
/// and `gap` comes before its timer, `then` after it.
fn across_a_refilter(to: &str, gap: &str, then: &str) -> (TempDir, Model) {
    let (dir, mut model) = hiding_at(to);
    let some = |model: &mut Model, notation: &str| {
        if !notation.is_empty() {
            keys(model, notation);
        }
    };
    let timer = click_keep(&mut model);
    some(&mut model, gap);
    model.update(timer);
    some(&mut model, then);
    (dir, model)
}

// A panel step holds only the rows it hid, and a tick or an outside reading
// inside its 50 ms lists it first, so that what started from a hidden row
// keeps it.
#[test]
fn a_panel_step_holds_only_what_it_hid() {
    // The step does not hide Alpha: nothing holds it, so an outside change
    // that takes it out of the filter takes it out of the list.
    let (dir, mut model) = hiding_at("v");
    let timer = click_keep(&mut model);
    model.update(timer);
    let moved = HIDING.replacen("Alpha +keep", "Alpha +other", 1);
    std::fs::write(dir.path().join("todo.txt"), moved)
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    assert_eq!(nrs(&model), [3, 5, 6]);
    assert!(model.rows.iter().all(|r| !r.sticky));
    assert_eq!(model.visual, None);
    // The step hides Charlie, which keys under way started from.
    // Each way an outside reading comes inside the step's 50 ms.
    for (typed, selecting) in [("jjjv", true), ("jjjd", false)] {
        for tick in [true, false] {
            let (dir, mut model) = hiding_at(typed);
            let timer = click_keep(&mut model);
            if tick {
                let msg = load_of(model.update(Msg::Minute)).read();
                model.update(msg);
            } else {
                let moved = HIDING.replacen("Echo +keep", "Echo2 +keep", 1);
                std::fs::write(dir.path().join("todo.txt"), moved)
                    .unwrap_or_else(|e| panic!("{e}"));
                reload(&mut model);
            }
            model.update(timer);
            let name = format!("{typed} {tick}");
            let held: Vec<_> =
                model.rows.iter().filter(|r| r.sticky).collect();
            assert_eq!(held.len(), 1, "{name}");
            assert_eq!(model.visual.is_some(), selecting, "{name}");
        }
    }
}

// A key acts on the task drawn under the cursor when it was pressed: each
// case names the tasks whose line the keys changed. What goes on past the
// timer stays with the row it started from.
#[test]
fn a_key_before_the_refilter_acts_on_the_rows_as_drawn() {
    for (to, gap, then, want) in [
        ("j", "x", "", ""),
        ("jjj", "x", "", "Charlie"),
        ("jjj", "dd", "", "Charlie"),
        ("jjj", "t", "", "Charlie"),
        ("jjj", "T", "", "Charlie"),
        ("jjj", "<C-a>", "", "Charlie"),
        ("jjj", "<C-x>", "", "Charlie"),
        ("jjj", "gd", "fri<CR>", "Charlie"),
        ("jjj", "a", "Z<CR>", "Charlie"),
        ("jjj", "2x", "", "Charlie Delta"),
        ("jjj", "2dd", "", "Charlie Delta"),
        ("tjjj", ".", "", "Alpha Charlie"),
        ("jjjv", "jx", "", "Charlie Delta"),
        ("vjjj", "T", "", "Alpha Bravo Free Charlie"),
        ("jjj", "d", "d", "Charlie"),
        ("jjj", "2", "x", "Charlie Delta"),
        ("jjjv", "", "x", "Charlie"),
        ("jjjv", "G", "x", "Charlie Delta Echo"),
        ("jjjjv", "gg", "x", "Alpha Free Delta"),
        ("vjjj", "", "T", "Alpha Free Charlie"),
        ("2", "", "dd", ""),
        // Free shows between the selected Bravo and Charlie: a selection,
        // a line or `gv` after it never takes Free.
        ("<C-w>3x|<C-w>1|vj", "", "x", ""),
        ("<C-w>3x|<C-w>1|vj", ":", "del<CR>", ""),
        (
            "<C-w>3x|<C-w>1|vj<Esc>",
            ":'<lt>,'>del<CR>",
            "",
            "Bravo Charlie",
        ),
        ("<C-w>3x|<C-w>1|vj<Esc>", "", ":'<lt>,'>del<CR>", ""),
        ("<C-w>3x|<C-w>1|vj<Esc>", "", "gvd", ""),
    ] {
        let (dir, _model) = across_a_refilter(to, gap, then);
        let file = todo_of(dir.path());
        let kept: Vec<&str> = file.lines().collect();
        let changed = HIDING
            .lines()
            .filter(|line| !kept.contains(line))
            .filter_map(|line| line.split(' ').next())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(changed, want, "{to} {gap} {then}: {file}");
    }
    // What is lit is what those keys write: the row the jump left is not.
    let (_dir, model) = across_a_refilter("vjjj", "G", "");
    assert_eq!(model.selected_rows(), Some((0, 3)));
}

// A task moves past the row drawn beside it.
#[test]
fn a_move_before_the_refilter_goes_by_the_rows_as_drawn() {
    for (key, want) in [
        ("J", "Delta +keep\nCharlie +gone\n"),
        ("K", "Charlie +gone\nFree +keep\n"),
    ] {
        let (dir, _model) = across_a_refilter("jjj", key, "");
        assert!(todo_of(dir.path()).contains(want), "{key}");
    }
}

// A motion counts from the row drawn, and the timer settles on the first
// row at or after where it ended. `gg`, `G` and a place in the list mean
// the same whatever is drawn, so they go by the list about to show.
#[test]
fn a_motion_before_the_refilter_lands_where_it_means() {
    for (to, key, want) in [
        ("", "j", "Free +keep"),
        ("j", "j", "Free +keep"),
        ("jjj", "j", "Delta +keep"),
        ("jjj", "k", "Free +keep"),
        ("jjj", "2j", "Echo +keep"),
        ("jjj", "L", "Echo +keep"),
        (BY_GONE, "H", "Bravo +gone dep:z"),
        (BY_GONE, "<C-f>", "Zed +gone id:z"),
        (BY_GONE, "gg", "Alpha +keep"),
        (BY_GONE, "5G", "Delta +keep"),
        (BY_KEEP, "G", "Zed +gone id:z"),
        (BY_KEEP, "2gg", "Charlie +gone"),
    ] {
        let (_dir, model) = across_a_refilter(to, key, "");
        assert_eq!(cursor_text(&model), want, "{to} {key}");
    }
}

const EVE: &str =
    "Pay due:2026-09-29\nPay2 due:2026-09-29\nRent due:2026-09-30\n";

/// The Today filter over a list whose first two tasks fall out of it with
/// the next day, and the clock to set to the new day.
fn on_the_eve() -> (TempDir, Model, Rc<Cell<Timestamp>>) {
    let dir = workdir(EVE);
    let now = Rc::new(Cell::new(instant(NOW)));
    let mut d = deps(dir.path(), plain());
    let clock = Rc::clone(&now);
    d.now = Box::new(move || clock.get());
    let mut model = started(d);
    settled(&mut model, "<C-w>5jjjjx");
    keys(&mut model, "<CR>");
    (dir, model, now)
}

const NEXT_DAY: &str = "2026-09-30T09:00:00Z";

// The first key after the day changed acts on the rows as drawn, and the
// new day shows after it. Keys that wait for more do not: the row they were
// typed over leaves at once, and the key that would write says so, writing
// nothing. A tick that brings the day takes tasks out of the view as an
// outside change does: at once, whatever is under way, none of them left as
// a sticky row.
#[test]
fn a_key_on_a_new_day_acts_on_the_rows_as_drawn() {
    type Row<'a> = (&'a str, &'a str, &'a str, Option<&'a [u32]>);
    let paid = EVE.replacen("Pay due", "x 2026-09-30 Pay due", 1);
    // Keys typed before the day came, the key after it (none: the tick of the
    // minute), the file then, and the rows left (none: not looked at).
    let table: [Row<'_>; 5] = [
        ("", "x", &paid, None),
        ("", "dd", EVE, None),
        ("", "", EVE, Some(&[3])),
        ("vj", "", EVE, Some(&[3])),
        ("d", "", EVE, Some(&[3])),
    ];
    for (typed, key, file, rows) in table {
        let (dir, mut model, now) = on_the_eve();
        assert_eq!(nrs(&model), [1, 2]);
        keys(&mut model, typed);
        now.set(instant(NEXT_DAY));
        if key.is_empty() {
            let msg = load_of(model.update(Msg::Minute)).read();
            model.update(msg);
        } else {
            keys(&mut model, key);
        }
        let name = format!("{typed} {key}");
        assert_eq!(todo_of(dir.path()), file, "{name}");
        let refused = model.message.text() == Some(LIST_CHANGED);
        assert_eq!(refused, key == "dd", "{name}");
        if let Some(rows) = rows {
            assert_eq!(nrs(&model), rows, "{name}");
            assert!(model.rows.iter().all(|r| !r.sticky), "{name}");
            assert_eq!(model.visual, None, "{name}");
        }
    }
}

// A day that takes a selected task out of the view hides it: not one byte of
// the list changed.
#[test]
fn a_new_day_that_hides_a_selected_task_says_so_on_gv() {
    let (dir, mut model, now) = on_the_eve();
    keys(&mut model, "/<C-u>due:today|due:tomorrow|\"Pay due\"<CR>");
    assert_eq!(nrs(&model), [1, 2, 3]);
    keys(&mut model, "ggvjj<Esc>");
    now.set(instant(NEXT_DAY));
    let msg = load_of(model.update(Msg::Minute)).read();
    model.update(msg);
    assert_eq!(nrs(&model), [1, 3]);
    keys(&mut model, "gv");
    let hidden = Some(Notice::VisualNotShown.words());
    assert_eq!(model.message.text(), hidden);
    keys(&mut model, "d");
    assert_eq!(todo_of(dir.path()), EVE);
}

// A day that shows a task between those of an open prompt refuses its `<CR>`
// once, as an outside insert does.
#[test]
fn a_day_showing_a_task_inside_an_open_prompt_refuses_once() {
    let dir = workdir("A\nB t:2026-09-30\nC\n");
    let now = Rc::new(Cell::new(instant(NOW)));
    let config = Config {
        hidden_tasks: vec![Hidden::Later],
        ..alone()
    };
    let mut d = deps(dir.path(), config);
    let clock = Rc::clone(&now);
    d.now = Box::new(move || clock.get());
    let mut model = started(d);
    keys(&mut model, "2gdfri");
    now.set(instant(NEXT_DAY));
    let msg = load_of(model.update(Msg::Minute)).read();
    model.update(msg);
    keys(&mut model, "<CR>");
    assert_eq!(model.message.text(), Some(Notice::Refused.words()));
    keys(&mut model, "<CR>");
    let want = "A due:2026-10-02\nB t:2026-09-30\nC due:2026-10-02\n";
    assert_eq!(todo_of(dir.path()), want);
}

#[test]
fn the_refilter_timer_leaves_the_message_alone() {
    let (_dir, mut model) = workdir_model(SPREAD, plain());
    let step = keys(&mut model, "<C-w>4x");
    model.update(Msg::Edited(Err(lsty_core::errs::Sys::Exited(1).into())));
    let said = model.message.text().map(str::to_owned);
    assert!(said.is_some());
    model.update(refiltering(&step).unwrap_or_else(|| panic!("no timer")));
    assert_eq!(nrs(&model), [1, 3]);
    assert_eq!(model.message.text(), said.as_deref());
}

#[test]
fn a_bar_with_a_space_beside_it_says_how_to_write_it() {
    let hint = "write a|b, without spaces around the bar";
    let (_dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "/a |b");
    let above = screen(&model, 100, 24).swap_remove(22);
    let want = format!("filter: \"|b\" has an empty alternative — {hint}");
    assert!(above.starts_with(&want), "{above}");
    let config = Config {
        filters: vec![ConfigFilter {
            name: "Either".to_owned(),
            query: "a| b".to_owned(),
        }],
        ..plain()
    };
    let (_, warnings) = catalog(&config);
    assert!(warnings[0].message().ends_with(hint), "{:?}", warnings[0]);
}

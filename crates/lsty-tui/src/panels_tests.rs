use std::{fs, path::Path};

use lsty_core::{
    config::{
        Config,
        DetailPosition::{self, Bottom, Right},
        Filter,
    },
    errs::Source,
    keys::Action,
    theme::Slot,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Color,
};
use tempfile::TempDir;

use crate::{
    focus::Focus,
    hints::dim,
    hit::Kind,
    layout::Size,
    model::Model,
    msg::{Gesture, Mouse, Msg},
    sidebar::panel_heights,
    test_util::{
        click, cursor_text, deps, expiry, keys, plain, press, reload, screen,
        started, todo_of, workdir, workdir_model,
    },
};

const LIST: &str = "(A) Call client +work.acme @phone due:2026-09-30 id:c1\n\
    Plan +work/q3\nBuy milk +home\nFix tap +home\n";

fn model(config: Config, size: (u16, u16), todo: &str) -> (TempDir, Model) {
    let (dir, mut model) = workdir_model(todo, config);
    model.update(Msg::Resize(size.0, size.1));
    (dir, model)
}

fn no_detail() -> Config {
    Config {
        show_detail: false,
        ..plain()
    }
}

fn names(model: &Model, panel: usize) -> Vec<String> {
    let entries = &model.panels[panel].entries;
    let at = |i: usize| entries.get(i).map(|e| e.spans(40));
    (0..entries.len())
        .filter_map(at)
        .map(|spans| spans.iter().map(|s| s.text.as_ref()).collect())
        .collect()
}

#[test]
fn a_panel_cursor_takes_counts_and_stops_at_the_ends() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    keys(&mut m, "<C-w>3");
    assert_eq!(m.focus, Focus::Projects);
    press(&mut m, "2j");
    assert_eq!(m.panels[0].cursor, 2);
    press(&mut m, "G");
    assert_eq!(m.panels[0].cursor, m.panels[0].entries.len() - 1);
    press(&mut m, "gg");
    assert_eq!(m.panels[0].cursor, 0);
    press(&mut m, "3G");
    assert_eq!(m.panels[0].cursor, 2);
    press(&mut m, "99k");
    assert_eq!(m.panels[0].cursor, 0);
    assert_eq!(m.cursor, 0, "the list's cursor did not move");
}

#[test]
fn the_filters_cursor_skips_the_rule() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    keys(&mut m, "<C-w>5");
    assert_eq!(m.focus, Focus::Filters);
    press(&mut m, "3j");
    assert_eq!(m.panels[2].cursor, 3);
    press(&mut m, "j");
    assert_eq!(m.panels[2].cursor, 5, "the rule is not an entry");
    press(&mut m, "k");
    assert_eq!(m.panels[2].cursor, 3);
}

#[test]
fn folding_hides_children_and_keeps_the_cursor_on_the_parent() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    keys(&mut m, "<C-w>3");
    assert_eq!(names(&m, 0).len(), 4);
    press(&mut m, "2j");
    assert!(names(&m, 0)[2].contains(".acme"));
    press(&mut m, "h");
    let shown = names(&m, 0);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown[m.panels[0].cursor].contains("▸+work"));
    assert_eq!(m.panel_rows()[0], 9, "the panel keeps its third");
    press(&mut m, "h");
    assert_eq!(names(&m, 0).len(), 2, "a folded node stays folded");
    press(&mut m, "l");
    assert_eq!(names(&m, 0).len(), 4);
    press(&mut m, "l");
    assert_eq!(names(&m, 0).len(), 4);
}

#[test]
fn a_fold_leaves_the_cursor_of_the_panel_it_shrinks_or_acts_on_in_view() {
    // (todo, height, keys, Projects view after them, fold key, panel that
    // shows its cursor): an unfold takes rows from the Filters; a fold
    // acts on a cursor that the wheel scrolled out of view.
    type Row = (
        &'static str,
        u16,
        &'static [&'static str],
        Option<usize>,
        &'static str,
        usize,
    );
    const TREE: &str = "t +a.x +b.x +c.x +d.x\n";
    const ROWS: [Row; 2] = [
        (
            LIST,
            18,
            &["<C-w>3", "2jh", "<C-w>5", "8j", "<C-w>3"],
            None,
            "l",
            2,
        ),
        (TREE, 9, &["<C-w>3"], Some(4), "h", 0),
    ];
    for (todo, height, before, top, fold, panel) in ROWS {
        let (_dir, mut m) = model(plain(), (130, height), todo);
        for k in before {
            keys(&mut m, k);
        }
        if let Some(top) = top {
            m.panels[0].top = top;
        }
        keys(&mut m, fold);
        let rows = m.panel_rows()[panel];
        assert!(m.panels[panel].seen(rows), "{todo:?} {fold}");
    }
}

#[test]
fn a_top_level_leaf_does_not_fold() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    keys(&mut m, "<C-w>3h");
    assert_eq!(names(&m, 0).len(), 4, "+home has no parent");
    keys(&mut m, "<C-w>5h");
    assert_eq!(m.panels[2].cursor, 0);
}

/// A key press, the focus it leaves, the message it leaves (`None` for
/// unchecked) and why, walked over one model in sequence.
type FocusStep = (&'static str, Focus, Option<&'static str>, &'static str);
const FOCUS_STEPS: &[FocusStep] = &[
    (
        "<C-w>p",
        Focus::List,
        Some("no box to go back to"),
        "nothing to go back to yet",
    ),
    ("<C-w>j", Focus::List, None, "nothing below the list"),
    (
        "<S-Tab>",
        Focus::Filters,
        None,
        "<S-Tab> reaches the last panel",
    ),
    ("<C-w>j", Focus::Filters, None, "the last panel stays"),
    (
        "<C-w>k<C-w>k<C-w>k",
        Focus::Projects,
        None,
        "k three times stops at the top",
    ),
    ("<C-w>l", Focus::List, None, "l returns to the list"),
    ("<C-w>w", Focus::Detail, None, "<C-w>w is <Tab>"),
    ("<C-w>W<C-w>W", Focus::Filters, None, "<C-w>W is <S-Tab>"),
    ("<C-w>p", Focus::List, None, "back to the box last focused"),
    ("<C-w>p", Focus::Filters, None, "and back again"),
    (
        "<C-w>1zs<C-w>p",
        Focus::List,
        None,
        "a box hidden since counts as none",
    ),
    (
        "<C-w>3zs<C-w>p",
        Focus::List,
        Some("no box to go back to"),
        "a box hidden since is refused",
    ),
    (
        "<C-w>wzizi<C-w>p",
        Focus::List,
        Some("no box to go back to"),
        "the detail panel is hidden: the one the list took the focus from",
    ),
    (
        "zi<C-w>p",
        Focus::Detail,
        None,
        "back to it once it is shown again",
    ),
];

#[test]
fn focus_moves_in_both_directions_and_back_to_the_last_one() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    for (step, want, message, why) in FOCUS_STEPS {
        keys(&mut m, step);
        assert_eq!(m.focus, *want, "{why}");
        if let Some(text) = message {
            assert_eq!(m.message.text(), Some(*text), "{why}");
        }
    }
}

/// What a `<C-w>o` scenario leaves: the focus, whether the sidebar is
/// shown, where the detail panel is drawn and whether `<C-w>o` is lit.
type Want = (Focus, bool, char, bool);
type WindowOnlyCase = (&'static str, (u16, u16), &'static str, Want);
const WINDOW_ONLY_CASES: &[WindowOnlyCase] = &[
    (
        "only the list is left",
        (130, 30),
        "zi<C-w>3<C-w>o",
        (Focus::List, false, '-', true),
    ),
    (
        "back to what it hid, in the same place",
        (130, 30),
        "zi<C-w>3<C-w>o<C-w>o",
        (Focus::List, true, 'B', true),
    ),
    (
        "only what it hid: the detail panel was already hidden",
        (130, 30),
        "zizi<C-w>o<C-w>o",
        (Focus::List, true, '-', true),
    ),
    (
        "the overlay sidebar comes back as an overlay, not docked",
        (70, 24),
        "<C-w>3<C-w>o<C-w>o",
        (Focus::List, true, 'B', true),
    ),
    (
        "only what it hid: the sidebar stays off as it was before",
        (130, 30),
        "zs<C-w>o<C-w>o",
        (Focus::List, false, 'R', true),
    ),
    (
        "zs made <C-w>o forget: a fresh hide, not the old restore",
        (130, 30),
        "<C-w>ozs<C-w>o",
        (Focus::List, false, '-', true),
    ),
    (
        "zi made <C-w>o forget: a fresh hide, not the old restore",
        (130, 30),
        "<C-w>ozi<C-w>o",
        (Focus::List, false, '-', true),
    ),
];

#[test]
fn c_w_o_keeps_or_restores_only_what_it_hid() {
    for (why, size, steps, (focus, sidebar, place, lit)) in WINDOW_ONLY_CASES {
        let (_dir, mut m) = model(plain(), *size, LIST);
        keys(&mut m, steps);
        assert_eq!(m.focus, *focus, "{why}");
        assert_eq!(m.sidebar_shown(), *sidebar, "{why}");
        assert_eq!(place_letter(&m), *place, "{why}");
        assert_eq!(!dim(m.answers()(Action::ToggleWindowOnly)), *lit, "{why}");
    }
}

#[test]
fn an_overlay_opened_by_focus_closes_with_the_focus() {
    let (_dir, mut m) = model(plain(), (70, 24), LIST);
    assert!(!m.sidebar_shown());
    keys(&mut m, "<C-w>3");
    assert!(m.overlay && m.sidebar_shown());
    keys(&mut m, "<C-w>5<Tab>");
    assert_eq!(m.focus, Focus::List);
    assert!(!m.sidebar_shown());
    keys(&mut m, "zs");
    assert!(m.overlay);
    m.update(Msg::Resize(100, 24));
    assert!(!m.overlay && m.docked(), "docked once there is room");
}

#[test]
fn gi_and_gs_leave_the_layout_as_it_is() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    let (place, sidebar) = (place_letter(&m), m.sidebar_shown());
    keys(&mut m, "gigs");
    assert_eq!(place_letter(&m), place);
    assert_eq!(m.sidebar_shown(), sidebar);
}

#[test]
fn the_filters_panel_lists_saved_filters_after_the_built_in_ones() {
    let filter = |name: &str, query: &str| Filter {
        name: name.to_owned(),
        query: query.to_owned(),
    };
    let config = Config {
        filters: vec![
            filter("Urgent", "pri:A"),
            filter("Doing", "is:doing"),
            filter("Broken", "is:bogus"),
            filter("Agents", "owner:agent1"),
        ],
        ..plain()
    };
    let (entries, warnings) = crate::filters::catalog(&config);
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Today",
            "Overdue",
            "Upcoming",
            "Doing",
            "Waiting",
            "No project",
            "Won't do",
            "Urgent",
            "Agents"
        ]
    );
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].message().starts_with("filters: \"Broken\": "));
}

/// A part's cells: (x, y, w, h).
type Cells = (u16, u16, u16, u16);

/// The sidebar's width, the list and the detail panel; a part not shown is
/// `None`.
type Parts = (Option<usize>, Cells, Option<Cells>);

/// A name, a screen size, the sidebar flag, the detail panel's least width
/// (`None`: panel off), and the parts.
type Case = (&'static str, (u16, u16), (bool, Option<u64>), Parts);

const GEOMETRY: [Case; 9] = [
    (
        "wide",
        (130, 30),
        (true, Some(120)),
        (Some(15), (15, 0, 76, 29), Some((91, 0, 39, 29))),
    ),
    (
        "detail below",
        (100, 30),
        (true, Some(120)),
        (Some(15), (15, 0, 85, 20), Some((15, 20, 85, 9))),
    ),
    (
        "narrow",
        (70, 24),
        (true, Some(120)),
        (None, (0, 0, 70, 16), Some((0, 16, 70, 7))),
    ),
    (
        "no sidebar",
        (130, 30),
        (false, Some(120)),
        (None, (0, 0, 91, 29), Some((91, 0, 39, 29))),
    ),
    (
        "detail beside at the least widths",
        (40, 24),
        (false, Some(0)),
        (None, (0, 0, 20, 23), Some((20, 0, 20, 23))),
    ),
    (
        "detail below one cell narrower",
        (39, 24),
        (false, Some(0)),
        (None, (0, 0, 39, 16), Some((0, 16, 39, 7))),
    ),
    (
        "alone",
        (130, 30),
        (false, None),
        (None, (0, 0, 130, 29), None),
    ),
    (
        "just tall enough for a panel below",
        (60, 7),
        (false, Some(120)),
        (None, (0, 0, 60, 3), Some((0, 3, 60, 3))),
    ),
    (
        "too short for a panel below",
        (60, 6),
        (false, Some(120)),
        (None, (0, 0, 60, 5), None),
    ),
];

fn rect(r: Rect) -> Cells {
    (r.x, r.y, r.width, r.height)
}

#[test]
fn the_parts_of_the_screen_have_the_sizes_of_the_layout() {
    for (what, size, (side, detail), want) in GEOMETRY {
        let config = Config {
            show_sidebar: side,
            show_detail: detail.is_some(),
            detail_min_width: detail.unwrap_or(0),
            ..plain()
        };
        let (_dir, m) = model(config, size, LIST);
        let dims = Size {
            w: usize::from(size.0),
            h: usize::from(size.1),
        };
        let panes = m.panes(dims);
        let got = (
            panes.sidebar.map(|s| usize::from(s.rect.width)),
            rect(panes.list),
            panes.detail.map(rect),
        );
        assert_eq!(got, want, "{what}");
    }
}

/// `R`ight, `B`elow or `-` for hidden: where the detail panel is drawn.
fn place_letter(m: &Model) -> char {
    match m.detail_place() {
        Some(Right) => 'R',
        Some(Bottom) => 'B',
        None => '-',
    }
}

/// (what, `detail_position`, size, steps, the place at the start and
/// after each step): a step is a `zi` (`None`) or a resize
type Place = (
    &'static str,
    DetailPosition,
    (u16, u16),
    &'static [Option<(u16, u16)>],
    &'static str,
);
const ZI: Option<(u16, u16)> = None;
const NARROW: Option<(u16, u16)> = Some((100, 30));
const WIDE: Option<(u16, u16)> = Some((130, 30));
const TINY: Option<(u16, u16)> = Some((60, 6));
const PLACES: [Place; 11] = [
    ("wide", Right, (130, 30), &[ZI; 4], "RB-RB"),
    (
        "narrow: right is skipped",
        Right,
        (100, 30),
        &[ZI; 4],
        "B-B-B",
    ),
    ("too short for any place", Right, (60, 6), &[ZI; 4], "-----"),
    (
        "too short for below, right first",
        Right,
        (130, 6),
        &[ZI; 4],
        "R-R-R",
    ),
    (
        "too short for below, bottom first",
        Bottom,
        (130, 6),
        &[ZI; 4],
        "-R-R-",
    ),
    ("bottom first, wide", Bottom, (130, 30), &[ZI; 4], "BR-BR"),
    ("bottom first, narrow", Bottom, (100, 30), &[ZI; 4], "B-B-B"),
    (
        "right falls to below and back",
        Right,
        (130, 30),
        &[NARROW, WIDE, TINY],
        "RBR-",
    ),
    (
        "below stays below",
        Right,
        (130, 30),
        &[ZI, NARROW, WIDE, TINY],
        "RBBB-",
    ),
    (
        "bottom does not fall to right",
        Bottom,
        (130, 30),
        &[NARROW, WIDE, TINY],
        "BBB-",
    ),
    (
        "chosen right falls to below",
        Bottom,
        (130, 30),
        &[ZI, NARROW, WIDE, TINY],
        "BRBR-",
    ),
];

#[test]
fn zi_cycles_the_detail_panel_and_a_resize_keeps_the_place_while_it_fits() {
    for (what, position, size, steps, want) in PLACES {
        let config = Config {
            detail_position: position,
            detail_min_width: 120,
            ..plain()
        };
        let (_dir, mut m) = model(config, size, LIST);
        let mut got = String::from(place_letter(&m));
        for step in steps {
            match step {
                None => {
                    keys(&mut m, "zi");
                }
                Some((w, h)) => {
                    m.update(Msg::Resize(*w, *h));
                }
            }
            got.push(place_letter(&m));
        }
        assert_eq!(got, want, "{what}");
    }
    // the focused panel still shows the selected link in its new place, with
    // the background its cursor row look gives it
    let (dir, mut m) = model(plain(), (130, 20), "Read https://x.org/a\n");
    let themes = dir.path().join("themes");
    fs::create_dir_all(&themes).unwrap_or_else(|e| panic!("{e}"));
    let theme = "[slots]\ncursorline = { bg = \"#ffffff\" }\n\
        [cursorline_slots]\nlink = { fg = \"#ffffff\", bg = \"#0000ff\" }\n";
    fs::write(themes.join("mine.toml"), theme)
        .unwrap_or_else(|e| panic!("{e}"));
    m.show_theme("mine");
    keys(&mut m, "<C-w>2zi");
    assert_eq!(m.focus, Focus::Detail);
    let mut buf = Buffer::empty(Rect::new(0, 0, 130, 20));
    m.draw(&mut buf);
    let lines = screen(&m, 130, 20);
    let y = lines.iter().position(|l| l.contains("│   https://x.org/a"));
    let y = y.unwrap_or_else(|| panic!("{lines:?}"));
    let x = lines[y]
        .split("https")
        .next()
        .map_or(0, |s| s.chars().count());
    let at = (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
    assert_eq!(buf[at].bg, Color::Rgb(0, 0, 255));
}

#[test]
fn names_and_details_draw_control_characters_as_pictures() {
    let todo = "Fix \u{1b}[31mred +pro\u{1b}j @c\u{7}x key\u{1}:v\u{2}\n";
    let (_dir, m) = model(plain(), (130, 30), todo);
    let lines = screen(&m, 130, 30);
    let text = lines.join("\n");
    assert!(text.contains("+pro\u{241b}j"), "sidebar:\n{text}");
    assert!(text.contains("key\u{2401}   v\u{2402}"), "detail:\n{text}");
    let mut buf = Buffer::empty(Rect::new(0, 0, 130, 30));
    m.draw(&mut buf);
    let raw = buf.content().iter();
    assert!(
        raw.into_iter()
            .all(|c| !c.symbol().chars().any(char::is_control))
    );
}

/// Types `typed` on the second of three tasks with the list focused, or
/// with the detail panel focused after the cursor is there; gives the file
/// and the focus.
fn typed_on_second(typed: &str, pane: bool) -> (String, Focus) {
    let todo = "A id:a\nB due:2026-10-01 id:b\nC\nD\n";
    let (dir, mut m) = model(plain(), (130, 30), todo);
    keys(&mut m, "j");
    if pane {
        keys(&mut m, "<C-w>2");
    }
    keys(&mut m, typed);
    (todo_of(dir.path()), m.focus)
}

#[test]
fn the_detail_panel_acts_on_the_task_shown_as_the_list_does() {
    const ROWS: [&str; 24] = [
        "x",
        "t",
        "tt",
        "tT",
        "dd",
        "J",
        "K",
        "<C-a>",
        "<C-x>",
        "gd2026-10-05<CR>",
        "gtk:v<CR>",
        "gTdue:2026-10-01<CR>",
        "ccNew<CR>",
        "iX<CR>",
        "aX<CR>",
        "IX<CR>",
        "oNew<CR>",
        "ONew<CR>",
        "yyp",
        "yyP",
        "xu",
        "xu<C-r>",
        "x.",
        "2x",
    ];
    for typed in ROWS {
        let list = typed_on_second(typed, false);
        let pane = typed_on_second(typed, true);
        assert_eq!(pane.0, list.0, "{typed}");
        assert_eq!(pane.1, Focus::Detail, "{typed}");
    }
}

#[test]
fn the_detail_panel_keeps_its_own_keys() {
    let todo = "A\nB file:a.md\nC\n";
    let (dir, mut m) = model(plain(), (130, 30), todo);
    keys(&mut m, "j<C-w>2");
    for typed in ["j", "k", "gg", "G", "<Tab>", "<C-w>1"] {
        keys(&mut m, typed);
        assert_eq!(todo_of(dir.path()), todo, "{typed}");
        assert_eq!(m.cursor, 1, "{typed}");
    }
    assert_eq!(m.focus, Focus::List, "<C-w>1 returns to the list");
    keys(&mut m, "<C-w>2<CR>");
    assert_eq!(
        todo_of(dir.path()),
        todo,
        "<CR> opens a link, edits nothing"
    );
}

#[test]
fn the_scroll_of_the_detail_panel_belongs_to_its_task() {
    let files: Vec<_> = (0..12).map(|i| format!("file:f{i:02}.md")).collect();
    let b = format!("B {}\n", files.join(" "));
    let todo = format!("A file:a.md file:b.md\n{b}C\n");
    let (dir, mut m) = model(plain(), (130, 12), &todo);
    keys(&mut m, "j<C-w>2G");
    assert_eq!(m.detail_link(), 11);
    assert_ne!(m.detail_top(), 0);
    // It stays with the task through an outside reorder around it.
    let scrolled = (m.detail_top(), m.detail_link());
    fs::write(dir.path().join("todo.txt"), format!("C\n{b}A file:a.md\n"))
        .unwrap();
    reload(&mut m);
    assert_eq!((m.detail_top(), m.detail_link()), scrolled);
    m.cursor_to_row(0);
    assert_eq!((m.detail_top(), m.detail_link()), (0, 0));
}

#[test]
fn deleting_the_last_task_from_the_detail_panel_returns_to_the_list() {
    let (dir, mut m) = model(plain(), (130, 30), "A\n");
    keys(&mut m, "<C-w>2dd");
    assert_eq!(todo_of(dir.path()).trim(), "");
    assert_eq!(m.focus, Focus::List);
}

#[test]
fn a_finished_task_has_no_note_beside_its_due_date() {
    const ROWS: [(&str, bool); 6] = [
        ("Fix due:2026-09-20", true),
        ("Fix due:2026-09-29", true),
        ("Fix due:2026-10-09", true),
        ("x 2026-09-28 Fix due:2026-09-20", false),
        ("x 2026-09-28 Fix due:2026-09-29", false),
        ("x 2026-09-28 Fix due:2026-10-09", false),
    ];
    for (line, note) in ROWS {
        let (_dir, m) = model(plain(), (130, 30), line);
        let text = screen(&m, 130, 30).join("\n");
        let due = &line[line.len() - 10..];
        assert!(text.contains(&format!("  {due}")), "{line}:\n{text}");
        let noted = text.contains("(today)")
            || text.contains(" overdue)")
            || text.contains("(in ");
        assert_eq!(noted, note, "{line}:\n{text}");
    }
}

/// (todo, the start of the sidebar's first row): the widest entry and its
/// count size the sidebar, with one spare cell, up to its limit; past it
/// the name is cut and its count stays.
const WIDE_NAMES: [(&str, &str); 2] = [
    ("Task +a-long-project\n", "│ +a-long-project  1/1│"),
    (
        "Task +a-project-with-a-very-long-name-indeed\n",
        "│ +a-project-with-a-very-… 1/1│",
    ),
];

#[test]
fn the_widest_name_sizes_the_sidebar_and_a_longer_one_is_cut() {
    for (todo, want) in WIDE_NAMES {
        let (_dir, m) = model(no_detail(), (130, 30), todo);
        let lines = screen(&m, 130, 30);
        assert!(lines[1].starts_with(want), "{lines:?}");
    }
}

#[test]
fn a_search_that_empties_the_list_takes_the_focus_from_the_detail_panel() {
    let (_dir, mut m) = model(plain(), (130, 30), LIST);
    keys(&mut m, "<C-w>2");
    assert_eq!(m.focus, Focus::Detail);
    keys(&mut m, "/zzz<CR>");
    assert!(m.rows.is_empty());
    assert_eq!(m.focus, Focus::List);
}

#[test]
fn a_set_that_empties_the_list_takes_the_focus_from_the_detail_panel() {
    let config = Config {
        hidden_tasks: Vec::new(),
        ..plain()
    };
    let (_dir, mut m) = model(config, (130, 30), "x 2026-01-01 done\n");
    keys(&mut m, "<C-w>2");
    assert_eq!(m.focus, Focus::Detail);
    keys(&mut m, ":set hidden_tasks=done<CR>");
    assert!(m.rows.is_empty());
    assert_eq!(m.focus, Focus::List);
}

#[test]
fn a_hidden_detail_panel_takes_no_focus() {
    let (_dir, mut m) = model(no_detail(), (70, 24), LIST);
    keys(&mut m, "<C-w>3<C-w>2");
    assert_eq!(m.focus, Focus::Projects);
    assert!(m.overlay);
}

#[test]
fn the_overlay_closes_when_the_detail_panel_takes_the_focus() {
    let (_dir, mut m) = model(plain(), (62, 14), LIST);
    keys(&mut m, "<C-w>3");
    assert!(m.overlay);
    keys(&mut m, "<C-w>2");
    assert_eq!(m.focus, Focus::Detail);
    assert!(!m.overlay);
}

/// The metadata lines, their white space squeezed.
fn fields(m: &Model) -> Vec<String> {
    let doc = m.detail_doc(40, 20);
    doc.lines[doc.places.len() + 1..]
        .iter()
        .map(|l| {
            let line: String = l.iter().map(|s| s.text.as_ref()).collect();
            line.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect()
}

#[test]
fn the_detail_panel_numbers_a_todo_task_not_an_archived_one() {
    let dir = workdir("A\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let config = Config {
        hidden_tasks: Vec::new(),
        ..plain()
    };
    let mut m = started(deps(dir.path(), config));
    m.update(Msg::Resize(130, 30));
    assert_eq!(fields(&m)[..2], ["state todo", "nr 1"]);
    press(&mut m, "j");
    assert_eq!(m.rows[m.cursor].source, Source::Done);
    assert!(fields(&m).iter().all(|f| !f.starts_with("nr")));
}

#[test]
fn the_detail_panel_shows_the_recurrence_of_a_task() {
    let (_dir, m) = model(plain(), (130, 30), "Pay rec:1w\nB\n");
    assert_eq!(fields(&m), ["state todo", "nr 1", "rec 1w"]);
}

/// `<C-w>j` then `<C-w>k` from the list, and where each leaves the focus.
fn down_and_up(config: Config, size: (u16, u16)) -> (Focus, Focus) {
    let (_dir, mut m) = model(config, size, LIST);
    keys(&mut m, "<C-w>j");
    let down = m.focus;
    m.set_focus(Focus::Detail);
    keys(&mut m, "<C-w>k");
    (down, m.focus)
}

#[test]
fn ctrl_w_j_and_k_move_between_the_list_and_a_detail_panel_below_it() {
    let bottom = Config {
        detail_position: Bottom,
        ..plain()
    };
    let hidden = Config {
        detail_position: Bottom,
        ..no_detail()
    };
    for (name, config, size, want) in [
        ("bottom", bottom, (130, 30), (Focus::Detail, Focus::List)),
        ("narrow", plain(), (100, 30), (Focus::Detail, Focus::List)),
        ("right", plain(), (130, 30), (Focus::List, Focus::Detail)),
        ("hidden", hidden, (130, 30), (Focus::List, Focus::List)),
    ] {
        assert_eq!(down_and_up(config, size), want, "{name}");
    }
}

/// Where `<C-w>l` and `<C-w>h` leave the focus from the list, `<C-w>h`
/// from the detail panel and `<C-w>l` from a sidebar panel.
fn sideways(config: Config, size: (u16, u16)) -> [Focus; 4] {
    let (_dir, mut m) = model(config.clone(), size, LIST);
    keys(&mut m, "<C-w>l");
    let right = m.focus;
    let (_dir, mut m) = model(config.clone(), size, LIST);
    keys(&mut m, "<C-w>h");
    let left = m.focus;
    let (_dir, mut m) = model(config.clone(), size, LIST);
    m.set_focus(Focus::Detail);
    keys(&mut m, "<C-w>h");
    let from_detail = m.focus;
    let (_dir, mut m) = model(config, size, LIST);
    keys(&mut m, "<C-w>3<C-w>l");
    [right, left, from_detail, m.focus]
}

#[test]
fn ctrl_w_h_and_l_reach_the_detail_panel_only_beside_the_list() {
    let under = |sidebar| Config {
        detail_position: Bottom,
        show_sidebar: sidebar,
        ..plain()
    };
    let no_sidebar = Config {
        show_sidebar: false,
        ..plain()
    };
    let hidden = Config {
        show_detail: false,
        ..plain()
    };
    let (l, p, d) = (Focus::List, Focus::Projects, Focus::Detail);
    for (name, config, size, want) in [
        ("beside", plain(), (130, 30), [d, p, l, l]),
        ("beside, no sidebar", no_sidebar, (130, 30), [d, p, l, l]),
        ("under", under(true), (130, 30), [l, p, p, l]),
        ("under, no sidebar", under(false), (130, 30), [l, p, p, l]),
        ("narrow", plain(), (100, 30), [l, p, p, l]),
        ("hidden", hidden, (130, 30), [l, p, p, l]),
    ] {
        assert_eq!(sideways(config, size), want, "{name}");
    }
}

fn shown(model: &Model, panel: usize) -> Vec<String> {
    let rows = names(model, panel);
    let words =
        |r: &String| r.split_whitespace().collect::<Vec<_>>().join(" ");
    rows.iter().map(words).collect()
}

/// The config, the todo file, the keys, the panel rows after them. `{s}`
/// is the sigil of the panel.
type Gone = (Config, &'static str, &'static str, &'static [&'static str]);

fn gone_cases() -> Vec<(&'static str, Gone)> {
    let shown_done = Config {
        hidden_tasks: Vec::new(),
        ..plain()
    };
    let hidden_done = Config {
        hidden_tasks: vec![
            lsty_core::config::Hidden::Done,
            lsty_core::config::Hidden::Archive,
        ],
        ..plain()
    };
    let auto = Config {
        auto_archive: true,
        ..shown_done.clone()
    };
    let one = "A {s}solo\nB keep\n";
    let sole = |todo: &'static str,
                keys: &'static str,
                rows: &'static [&'static str]| {
        (shown_done.clone(), todo, keys, rows)
    };
    vec![
        ("delete", sole(one, "dd", &[])),
        ("edit", sole(one, "A<C-w><CR>", &[])),
        ("untag key", sole(one, "gT{s}solo<CR>", &[])),
        ("untag command", sole(one, ":untag 1 {s}solo<CR>", &[])),
        ("done shown", sole(one, "x", &["{s}solo 0/1"])),
        ("done hidden", (hidden_done, one, "x", &["{s}solo 0/1"])),
        ("archive", (auto, one, "x", &[])),
        ("add", sole("B keep\n", "oC {s}solo<CR>", &["{s}solo 1/1"])),
        (
            "typed, then added",
            sole("B keep\n", "/{s}solo<CR>oC {s}solo<CR>", &["={s}solo 1/1"]),
        ),
        ("undo add", sole("B keep\n", "oC {s}solo<CR>u", &[])),
        ("undo delete", sole(one, "ddu", &["{s}solo 1/1"])),
        ("redo delete", sole(one, "ddu<C-r>", &[])),
        ("last child", sole("A {s}w.acme\nB keep\n", "dd", &[])),
        (
            "parent used",
            sole("A {s}w.acme\nB {s}w\n", "dd", &["{s}w 1/1"]),
        ),
        (
            "sibling left",
            sole("A {s}w.a\nB {s}w.b\n", "dd", &["▾{s}w 1/1", ".b 1/1"]),
        ),
    ]
}

// A name with no task left leaves its panel in the redraw of the write;
// a done task keeps it, shown or hidden.
#[test]
fn a_name_with_no_use_left_leaves_its_panel() {
    for (name, (config, todo, ks, rows)) in gone_cases() {
        for (panel, s) in [(0, "+"), (1, "@")] {
            let todo = todo.replace("{s}", s);
            let (_dir, mut m) = model(config.clone(), (130, 30), &todo);
            keys(&mut m, &ks.replace("{s}", s));
            let want: Vec<String> =
                rows.iter().map(|r| r.replace("{s}", s)).collect();
            assert_eq!(shown(&m, panel), want, "{name} {s}");
        }
    }
}

/// Another program takes the last task of a name out: the todo file before
/// and after it, the done file after it, the filter text, the project and
/// context rows then and how many tasks are listed.
type Taken = (
    [&'static str; 3],
    &'static str,
    [&'static [&'static str]; 2],
    usize,
);

const TAKEN: [Taken; 8] = [
    // `@solo`, which the text does not name, leaves.
    (
        ["A +solo @solo\nB +a +c @b\n", "B +a +c @b\n", ""],
        "+c @b -is:later +a|+solo",
        [&["&+a 1/1", "=+c 1/1", "|+solo 0/0"], &["=@b 1/1"]],
        1,
    ),
    // The done file still counts, and does not list what is not named.
    (
        ["A @bug\nB @w\n", "B @w\n", "x A @bug @old\n"],
        "@bug",
        [&[], &["=@bug 0/1", "@w 1/1"]],
        0,
    ),
    (
        ["A @bug\nB @w\n", "B @w\n", ""],
        "-@bug",
        [&[], &["-@bug 0/0", "@w 1/1"]],
        1,
    ),
    (
        ["A @bug\nB @w\n", "B @w\n", ""],
        "@bug|@w",
        [&[], &["=@bug 0/0", "|@w 1/1"]],
        1,
    ),
    (
        ["A +a|b\nB\n", "B\n", ""],
        "+\"a|b\"",
        [&["=+a|b 0/0"], &[]],
        0,
    ),
    // The level above is listed with it, unmarked.
    (
        ["A +w.acme\nB\n", "B\n", "x A +w.acme\nx C +w\n"],
        "+w.acme",
        [&["▾+w 0/2", "= .acme 0/1"], &[]],
        0,
    ),
    // A term of two kinds marks no panel, so it lists no name.
    (
        ["A @bug\nB +w\n", "B +w\n", ""],
        "@bug|+w",
        [&["+w 1/1"], &[]],
        1,
    ),
    // An entry of the Filters panel
    (["A +x\nB\n", "B\n", ""], "is:doing", [&[], &[]], 0),
];

/// Another program writes both files.
fn rewrite(m: &mut Model, dir: &TempDir, todo: &str, done: &str) {
    for (name, text) in [("todo.txt", todo), ("done.txt", done)] {
        fs::write(dir.path().join(name), text)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    reload(m);
}

// A name the filter text holds stays in it and in its panel, marked, when
// its last task goes, comes back in place, and leaves only with the text;
// entered when no task has it, it is listed the same. A search still open
// marks nothing.
#[test]
fn a_rewrite_that_takes_the_last_use_leaves_the_filter_text_alone() {
    for ([before, after, done], typed, want, rows) in TAKEN {
        let (dir, mut m) = model(plain(), (130, 30), before);
        let panels = |m: &Model| [0, 1, 2].map(|p| shown(m, p));
        let listed = panels(&m);
        rewrite(&mut m, &dir, after, done);
        let gone = panels(&m);
        rewrite(&mut m, &dir, before, "");
        keys(&mut m, &format!("/{typed}"));
        rewrite(&mut m, &dir, after, done);
        assert_eq!(panels(&m), gone, "{typed}: still typing");
        rewrite(&mut m, &dir, before, "");
        keys(&mut m, "<CR>");
        let marked = (panels(&m), m.rows.len());
        for _ in 0..2 {
            rewrite(&mut m, &dir, after, done);
            assert_eq!([shown(&m, 0), shown(&m, 1)], want, "{typed}");
            assert_eq!((m.rows.len(), m.search.text()), (rows, typed));
            rewrite(&mut m, &dir, before, "");
            assert_eq!((panels(&m), m.rows.len()), marked, "{typed}: back");
        }
        keys(&mut m, "<Esc>");
        assert_eq!(panels(&m), listed, "{typed}: back, then taken out");
        keys(&mut m, &format!("/{typed}<CR>"));
        rewrite(&mut m, &dir, after, done);
        keys(&mut m, "<Esc>");
        let out = (panels(&m), m.search.text());
        assert_eq!(out, (gone, ""), "{typed}: gone, then taken out");
        keys(&mut m, &format!("/{typed}<CR>"));
        assert_eq!([shown(&m, 0), shown(&m, 1)], want, "{typed}: entered");
    }
}

/// Clicks the show switch whose row of the screen holds `word`.
fn click_switch(m: &mut Model, word: &str) {
    let lines = screen(m, 130, 30);
    let y = (0..30)
        .find(|&y| {
            m.hit(Position::new(3, y)).kind == Kind::Toggle
                && lines[usize::from(y)].contains(word)
        })
        .unwrap_or_else(|| panic!("no {word} switch"));
    click(m, 3, y);
}

/// A key that took the name off its last task, then the sticky row going
/// by what `then` does: the entry stays until `x` steps it out.
fn edited_name_stays(then: fn(&mut Model, &Path)) {
    let (dir, mut m) = model(plain(), (130, 30), "A @bug\nB @z\n");
    keys(&mut m, "<C-w>4x<C-w>1A<C-w><CR>");
    assert!(!m.sticky.is_empty());
    assert_eq!(shown(&m, 1), ["=@bug 0/0", "@z 1/1"]);
    then(&mut m, dir.path());
    assert_eq!(shown(&m, 1), ["=@bug 0/0", "@z 1/1"]);
    assert_eq!(m.rows.len(), 0);
    keys(&mut m, "<C-w>4x");
    assert_eq!(shown(&m, 1), ["-@bug 0/0", "@z 1/1"]);
    keys(&mut m, "x");
    assert_eq!(shown(&m, 1), ["@z 1/1"]);
    keys(&mut m, "x");
    assert_eq!(shown(&m, 1), ["=@z 1/1"], "the cursor is on its neighbour");
}

/// The person's own `key` takes the last task of a chosen name out, then
/// `<C-r>` does, after `u`: `stuck` rows are held until the next key.
fn own_key_keeps_the_name(key: &str, count: &str, stuck: usize) {
    let todo = "A +solo\nB keep +x\nC +x\n";
    let config = Config {
        auto_archive: true,
        ..plain()
    };
    let (_dir, mut m) = model(config, (130, 30), todo);
    let solo = |count: &str| [format!("=+solo {count}"), "+x 2/2".into()];
    keys(&mut m, "<C-w>3x<C-w>1");
    for press in [key, "<C-r>"] {
        keys(&mut m, press);
        assert_eq!(shown(&m, 0), solo(count), "{key}, {press}");
        assert_eq!(m.rows.len(), stuck, "{key}, {press}");
        keys(&mut m, "j");
        assert_eq!(shown(&m, 0), solo(count), "{key}, {press}, j");
        assert_eq!(m.rows.len(), 0, "{key}, {press}, j");
        keys(&mut m, "u");
        assert_eq!(shown(&m, 0), solo("1/1"), "{key}, {press}, u");
        assert_eq!(m.rows.len(), 1, "{key}, {press}, u");
    }
}

// A chosen name stays, with its filter, when the person's own key leaves
// it no task: at once when the key left no sticky row, else when its rows
// go.
#[test]
fn a_chosen_name_stays_when_no_task_has_it() {
    own_key_keeps_the_name("dd", "0/0", 0);
    own_key_keeps_the_name("x", "0/1", 1);
    own_key_keeps_the_name("gT+solo<CR>", "0/0", 1);
    // The next key, alone or after an outside change; a click on a switch,
    // which owes a refilter, then the timer or a key that lists the rows
    // again.
    for then in [
        (|m, _| {
            keys(m, "j");
        }) as fn(&mut Model, &Path),
        |m, dir| {
            fs::write(dir.join("todo.txt"), "A\nC @z\n")
                .unwrap_or_else(|e| panic!("{e}"));
            reload(m);
            assert_eq!(held(m), 1, "the row is held until the next key");
            keys(m, "j");
        },
        |m, _| {
            click_switch(m, "Later");
            m.flush_refilter();
        },
        |m, _| {
            click_switch(m, "Later");
            keys(m, "s");
        },
    ] {
        edited_name_stays(then);
    }
}

// The panel cursor lands on the row that takes the place of its row,
// else on the last.
#[test]
fn the_panel_cursor_lands_on_the_row_that_takes_its_place() {
    let todo = "A +a\nB +b\nC +c\nD +d\n";
    let (_dir, mut m) = model(plain(), (130, 30), todo);
    keys(&mut m, "<C-w>3j<C-w>1jdd");
    assert_eq!(shown(&m, 0), ["+a 1/1", "+c 1/1", "+d 1/1"]);
    assert_eq!(m.panels[0].cursor, 1, "+c took its place");
    keys(&mut m, "Gdd");
    assert_eq!(shown(&m, 0), ["+a 1/1", "+c 1/1"]);
    assert_eq!(m.panels[0].cursor, 1, "its own row");
    keys(&mut m, "Gdd");
    assert_eq!(shown(&m, 0), ["+a 1/1"]);
    assert_eq!(m.panels[0].cursor, 0, "the last row");
}

/// How many rows are held in view.
fn held(m: &Model) -> usize {
    m.rows.iter().filter(|r| r.sticky).count()
}

// A row held in view after an action leaves at the next key or mouse
// input that takes the message down or puts up another, or when the notice
// of the action ends; the key that holds a row does not release it, and a
// wheel turn leaves both up.
#[test]
fn rows_held_in_view_leave_at_the_next_key_or_with_the_notice() {
    const THEN: [&str; 14] = [
        "", "j", "<C-w>1", "<C-w>2", "<C-w>5", ":", "i", "?", "zz", "x", "g",
        "3", "wheel", "paste",
    ];
    for then in THEN {
        for (pane, archive) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let what = format!("{then:?}, pane {pane}, archive {archive}");
            let config = Config {
                auto_archive: archive,
                ..plain()
            };
            let (_dir, mut m) =
                model(config, (130, 30), "A id:a\nB id:b\nC\nD\n");
            keys(&mut m, "<C-w>5x<C-w>1");
            keys(&mut m, if pane { "j<C-w>2" } else { "j" });
            let timer = expiry(&keys(&mut m, "x"));
            assert_eq!(held(&m), 1, "{what}: held");
            let said = m.message.text().map(str::to_owned);
            let wheel = Msg::Mouse(Mouse {
                gesture: Gesture::Wheel { up: false },
                at: Position::new(0, 0),
                shift: false,
            });
            match then {
                "" => drop(m.update(timer.expect("a timer was set"))),
                "wheel" => drop(m.update(wheel)),
                "paste" => drop(m.update(Msg::Paste("Z".to_owned()))),
                _ => drop(keys(&mut m, then)),
            }
            // A second `x` completes the next task and holds it too; a
            // wheel turn leaves the row and its message up.
            let kept = then == "wheel";
            let rows = if then == "x" { 2 } else { usize::from(kept) };
            assert_eq!(held(&m), rows, "{what}: left");
            // The message that names the rows goes when they do.
            let same = m.message.text() == said.as_deref();
            assert!(same == kept || then == "x", "{what}");
        }
    }
}

// A move counts over the rows that stay: the held rows are already gone
// for it, and a cursor on a held one moves to its neighbour.
#[test]
fn a_move_after_a_row_is_held_counts_over_the_rows_that_stay() {
    const MOVES: [(&str, &str); 13] = [
        ("jjxk", "B"),
        ("jjxkk", "A"),
        ("jjxj", "E"),
        ("jjxgg", "A"),
        ("jjxG", "E"),
        ("jjx2k", "A"),
        ("jjx<C-u>", "A"),
        ("jjxH", "A"),
        ("jjxxk", "B"),
        ("jjxxkk", "A"),
        ("jjjx2k", "B"),
        ("jjjxk", "C"),
        ("Gxk", "D"),
    ];
    for (typed, at) in MOVES {
        for archive in [false, true] {
            let config = Config {
                auto_archive: archive,
                hidden_tasks: vec![
                    lsty_core::config::Hidden::Done,
                    lsty_core::config::Hidden::Archive,
                ],
                ..plain()
            };
            let (_dir, mut m) = model(config, (130, 30), "A\nB\nC\nD\nE\n");
            keys(&mut m, typed);
            let cursor = cursor_text(&m);
            assert_eq!(cursor, at, "{typed:?}, archive {archive}");
        }
    }
}

// A cursor on a held row in the middle steps to its neighbour.
#[test]
fn a_move_from_a_held_row_goes_to_its_neighbour() {
    let config = Config {
        hidden_tasks: vec![lsty_core::config::Hidden::Blocked],
        ..plain()
    };
    let (_dir, mut m) = model(config, (130, 30), "A id:a\nx B dep:a\nC\nD\n");
    keys(&mut m, "jx");
    assert_eq!(held(&m), 1, "held");
    keys(&mut m, "j");
    assert_eq!(cursor_text(&m), "C");
}

#[test]
fn only_an_entry_of_the_focused_panel_has_the_cursor_fill() {
    let todo = "a +work\nb +home\n";
    for (panel, want) in [("<C-w>3", vec![1]), ("<C-w>4", vec![])] {
        let (_dir, mut m) = model(no_detail(), (60, 16), todo);
        keys(&mut m, panel);
        let mut buf = Buffer::empty(Rect::new(0, 0, 60, 16));
        m.draw(&mut buf);
        let fill = m.styles.fill(Slot::Cursorline).bg;
        let filled: Vec<u16> =
            (0..16).filter(|&y| Some(buf[(1, y)].bg) == fill).collect();
        assert_eq!(filled, want, "{panel}");
    }
}

#[test]
fn a_cursor_whose_entries_are_gone_lands_on_the_last_entry() {
    let (dir, mut m) = model(plain(), (130, 30), "A +b\nB +c\n");
    assert_eq!(m.panels[0].cursor, 0);
    fs::write(dir.path().join("todo.txt"), "A +x\nB +y\nC +z\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut m);
    assert_eq!(m.panels[0].entries.len(), 3);
    assert_eq!(m.panels[0].cursor, 2);
}

#[test]
fn a_motion_to_the_rule_takes_the_nearest_entry_in_view() {
    // The rule is the fifth entry of the filters: at the bottom of five
    // rows and in the middle of nine.
    for (height, notation, want) in [(12, "L", 3), (16, "M", 5)] {
        let (_dir, mut m) = model(plain(), (130, height), "A +p\n");
        keys(&mut m, "<C-w>5");
        keys(&mut m, notation);
        assert_eq!(m.panels[2].cursor, want, "{height} {notation}");
    }
}

#[test]
fn the_panels_start_at_a_third_and_trade_blank_rows_then_entries() {
    // (lines, entries of Projects, Contexts, Filters) and the heights
    // of the three panels, borders included
    type Row = (usize, [usize; 3], [usize; 3]);
    const ROWS: [Row; 25] = [
        // each fits: nothing moves
        (30, [3, 2, 2], [10, 10, 10]),
        (12, [0, 0, 0], [4, 4, 4]),
        // Filters takes the blank rows of the panel with most, the tie
        // going to the lower panel
        (30, [3, 2, 12], [10, 6, 14]),
        (31, [3, 2, 12], [10, 7, 14]),
        (32, [3, 2, 12], [11, 7, 14]),
        (18, [3, 2, 12], [4, 3, 11]),
        (30, [3, 12, 2], [10, 13, 7]),
        (30, [14, 2, 2], [15, 5, 10]),
        // then a panel above takes shown entries from the ones below,
        // each keeping 3 entries
        (30, [25, 4, 8], [20, 5, 5]),
        (30, [25, 2, 12], [22, 3, 5]),
        (30, [25, 25, 8], [4, 21, 5]),
        (18, [9, 9, 9], [4, 9, 5]),
        (22, [9, 9, 9], [7, 10, 5]),
        // too short for 3 entries each: the minimum drops to 2, then 1,
        // for all together
        (12, [9, 9, 9], [3, 5, 4]),
        (11, [9, 9, 9], [3, 4, 4]),
        (10, [9, 9, 9], [3, 3, 4]),
        (9, [3, 6, 12], [2, 4, 3]),
        (8, [9, 9, 9], [2, 3, 3]),
        (7, [9, 9, 9], [2, 2, 3]),
        // too short for the floors
        (6, [9, 9, 9], [2, 2, 2]),
        (4, [9, 9, 9], [1, 1, 2]),
        (1, [9, 9, 9], [0, 1, 0]),
        (0, [9, 9, 9], [0, 0, 0]),
        // a panel below its 3 entries takes them from the others
        (14, [9, 9, 9], [4, 5, 5]),
        (13, [9, 9, 9], [4, 4, 5]),
    ];
    for (lines, entries, want) in ROWS {
        assert_eq!(panel_heights(lines, entries), want, "{lines} {entries:?}");
    }
}

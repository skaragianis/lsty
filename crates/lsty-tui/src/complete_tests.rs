use std::{cell::Cell, fs, path::Path, rc::Rc};

use lsty_core::{config::Config, errs, ops::IdSource};
use ratatui::layout::Rect;

use crate::{
    complete::{POPUP_ROWS, ring},
    field::Field,
    model::Model,
    msg::{Button, Gesture, Msg},
    segments::line_field,
    test_util::{
        Between, NOW, alone, click, deps, gesture, instant, keys, press,
        reload, started, todo_of, workdir,
    },
};

const LIST: &str = "Write parser +spec01 id:parser\n\
    Add CLI ls +spec01 dep:parser\n\
    Write docs +spec01\n\
    Write docs +spec02 due:2026-10-02\n\
    Call client\n";

const DONE: &str = "x 2026-09-01 Fix tap +home @phone\n\
    x 2026-09-02 Send report +work @email\n\
    x 2026-09-03 Pitch +work.acme\n";

fn model_of(dir: &Path) -> Model {
    started(deps(dir, alone()))
}

/// A folder with the list and the archive of the specification.
fn listed() -> tempfile::TempDir {
    let dir = workdir(LIST);
    fs::write(dir.path().join("done.txt"), DONE).unwrap();
    dir
}

/// The labels of the popup; none when it is closed.
fn labels(model: &Model) -> Vec<String> {
    model
        .popup()
        .map_or_default(|p| p.cands.iter().map(|c| c.label.clone()).collect())
}

/// The selected candidate of the popup; none when it is closed.
fn selected(model: &Model) -> Option<usize> {
    model.popup().map(|p| p.at)
}

fn text_of(model: &Model) -> String {
    model
        .edit
        .as_ref()
        .map_or_default(|d| d.field.text().to_owned())
}

/// The model with the field open on the last task and `typed` in it.
fn typing(dir: &Path, typed: &str) -> Model {
    let mut model = model_of(dir);
    press(&mut model, &format!("Ga{typed}"));
    model
}

#[test]
fn a_word_is_the_text_from_the_last_space_to_the_cursor() {
    let at = |text: &str, cursor: usize| {
        let field = Field::locked(text, &[], 0, cursor);
        let span = field.word_before();
        let from = field.chars(span.start);
        (!span.is_empty()).then(|| (from, field.slice(span)))
    };
    assert_eq!(at("Call +wo", 8), Some((5, "+wo".to_owned())));
    assert_eq!(at("+wo", 3), Some((0, "+wo".to_owned())));
    assert_eq!(at("Call ", 5), None);
    assert_eq!(at("", 0), None);
    assert_eq!(at("client", 3), Some((0, "cli".to_owned())));
    assert_eq!(at("client", 6), Some((0, "client".to_owned())));
    // Only a space or a tab ends a word, as in the line.
    assert_eq!(at("a\tb", 3), Some((2, "b".to_owned())));
    assert_eq!(at("a\u{a0}b", 4), Some((0, "a\u{a0}b".to_owned())));
}

#[test]
fn a_token_is_swapped_wherever_it_stands() {
    let mut field = Field::locked("a dep:x b dep:x dep:xy", &[], 0, 20);
    field.swap_token("dep:x", "dep:zzz");
    assert_eq!(field.text(), "a dep:zzz b dep:zzz dep:xy");
    assert_eq!(field.chars(field.cursor()), 24);
    // The cursor in a word that goes ends after the word put for it.
    let mut field = Field::locked("+long +long b", &[], 0, 10);
    field.swap_token("+long", "+x");
    assert_eq!(field.text(), "+x +x b");
    assert_eq!(field.chars(field.cursor()), 5);
    // A word that goes with the gap after it leaves the cursor where it
    // was in the word, at its end or after it, never before the word's
    // place; the done mark's floor hides this on a short line.
    let line = "x 2026-12-01 +a id:z";
    // A cursor between the gaps the word took rests on the edit.
    for (line, at, text, want) in [
        ("x +a id:z", 4, "x id:z", 2),
        ("x +a id:z", 9, "x id:z", 6),
        (line, 14, "x 2026-12-01 id:z", 13),
        (line, 15, "x 2026-12-01 id:z", 13),
        (line, 16, "x 2026-12-01 id:z", 13),
        ("a  +a  id:1", 6, "a  id:1", 3),
        ("a +a  +a id:1", 0, "a id:1", 0),
        ("+a \u{301}x", 0, " \u{301}x", 0),
    ] {
        let mut field = line_field(line, at, true);
        field.swap_token("+a", "");
        assert_eq!(field.text(), text);
        assert_eq!(field.chars(field.cursor()), want, "{line} {at}");
    }
    // A mark on the space before makes a word of its own; a prepended
    // mark joins the space after the word to one cluster, so the word runs
    // on to it.
    for (line, want) in [
        ("dep:a \u{301}dep:a", "dep:b \u{301}dep:a"),
        ("dep:a\u{600} dep:a", "dep:a\u{600} dep:b"),
    ] {
        let mut field = line_field(line, 0, true);
        field.swap_token("dep:a", "dep:b");
        assert_eq!(field.text(), want, "{line:?}");
    }
}

// Names of both files, by prefix.
#[test]
fn names_come_from_both_files_in_byte_order() {
    let dir = listed();
    let model = typing(dir.path(), " +");
    let all = ["+home", "+spec01", "+spec02", "+work", "+work.acme"];
    assert_eq!(labels(&model), all);
    let model = typing(dir.path(), " +W");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    let model = typing(dir.path(), " @");
    assert_eq!(labels(&model), ["@email", "@phone"]);
    let model = typing(dir.path(), " +zzz");
    assert_eq!(labels(&model), Vec::<String>::new());
    // A name that would be put in as another word, or be refused, is not
    // offered.
    let dir = workdir(b"+caf\xe9 +a\xe2\x80\xa8b +a\x07b\nx\n");
    assert_eq!(labels(&typing(dir.path(), " +")), ["+a\u{7}b"]);
}

// A sentence that ends in a name adds no name of its own, and typing the
// dot towards a child still offers the child.
#[test]
fn punctuation_after_a_name_is_not_a_candidate() {
    let dir = workdir("Ship it for +work.\nPlan +work.acme, @phone.\n");
    let model = typing(dir.path(), " +");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    let model = typing(dir.path(), " +work.");
    assert_eq!(labels(&model), ["+work.acme"]);
    let model = typing(dir.path(), " @");
    assert_eq!(labels(&model), ["@phone"]);
}

// A name that holds the typed text comes after the names that start with
// it and the names with a part that does; a context never answers `+`.
#[test]
fn a_name_matches_anywhere_after_the_others() {
    let dir = listed();
    let model = typing(dir.path(), " +ork");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    let model = typing(dir.path(), " +pec0");
    assert_eq!(labels(&model), ["+spec01", "+spec02"]);
    let model = typing(dir.path(), " +o");
    assert_eq!(labels(&model), ["+home", "+work", "+work.acme"]);
    let model = typing(dir.path(), " @ho");
    assert_eq!(labels(&model), ["@phone"]);
    let mut model = typing(dir.path(), " +ork");
    keys(&mut model, "<Tab>");
    assert!(text_of(&model).ends_with(" +work"), "{}", text_of(&model));
}

// A name may end in plus signs, and a sigil inside a word starts a name.
#[test]
fn a_name_with_plus_signs_and_a_split_word_are_candidates() {
    let dir = workdir("Port +c++ @c++\nCall +work@home\n");
    let model = typing(dir.path(), " +");
    assert_eq!(labels(&model), ["+c++", "+work"]);
    let model = typing(dir.path(), " @");
    assert_eq!(labels(&model), ["@c++", "@home"]);
}

// A name matches at a part after `.` or `/` too, after the names that
// start with the word.
#[test]
fn names_match_at_a_part() {
    let dir = listed();
    let model = typing(dir.path(), " +ac");
    assert_eq!(labels(&model), ["+work.acme"]);
    let model = typing(dir.path(), " @ac");
    assert_eq!(labels(&model), Vec::<String>::new());
}

// Keys need two characters and no colon.
#[test]
fn keys_are_offered_for_two_characters_without_a_colon() {
    let dir = listed();
    let rows: [(&str, &[&str]); 11] = [
        (" ue", &[]),
        (" art", &[]),
        (" du", &["due:"]),
        (" DU", &["due:"]),
        (" d", &[]),
        (" de", &["dep:"]),
        (" t:", &[]),
        (" st", &["started:"]),
        (" en", &["ended:"]),
        (" ow", &["owner:"]),
        (" zz", &[]),
    ];
    for (typed, want) in rows {
        let model = typing(dir.path(), typed);
        assert_eq!(labels(&model), want, "{typed:?}");
    }
}

// A closed popup stays closed until the word changes. Every
// close key keeps the field open with what was typed (3zx4).
#[test]
fn a_closed_popup_opens_again_when_the_word_changes() {
    for close in ["<Esc>", "<C-c>", "<C-e>", "<C-g>"] {
        let dir = listed();
        let mut model = typing(dir.path(), " +w");
        keys(&mut model, close);
        assert_eq!(labels(&model), Vec::<String>::new(), "{close}");
        assert!(model.edit.is_some(), "{close}");
        assert_eq!(text_of(&model), "Call client +w", "{close}");
        press(&mut model, "o");
        assert_eq!(labels(&model), ["+work", "+work.acme"], "{close}");
    }
}

// Accepting keeps INSERT mode and adds no space. Every accept key
// does the same (3zx4).
#[test]
fn accepting_puts_the_candidate_in_place_of_the_word() {
    let dir = listed();
    for accept in ["<Tab>", "<CR>", "<C-y>"] {
        let mut model = typing(dir.path(), " +w");
        keys(&mut model, accept);
        assert_eq!(text_of(&model), "Call client +work", "{accept}");
    }
    // The cursor ends after the name and its space, before the next word.
    let mut model = typing(dir.path(), " call bob");
    keys(&mut model, "<Left><Left><Left>+<Tab>");
    let cursor = model.edit.as_ref().map(|d| d.field.chars(d.field.cursor()));
    assert_eq!(cursor, Some("Call client call +home ".chars().count()));
    assert_eq!(labels(&model), Vec::<String>::new());
    assert!(model.edit.is_some());
}

/// A folder holding a list that spells a project and a context twice.
fn spelled() -> tempfile::TempDir {
    workdir("Plan +LSTY-rs @Phone\nPlan +lsty @phone\nCall client\n")
}

#[test]
fn the_word_typed_comes_first_and_enter_saves_on_it() {
    for (typed, first) in [(" +lsty", "+lsty"), (" @phone", "@phone")] {
        let dir = spelled();
        let mut model = typing(dir.path(), typed);
        assert_eq!(labels(&model).first().map(String::as_str), Some(first));
        keys(&mut model, "<CR>");
        assert!(model.edit.is_none(), "{typed}");
        let saved = todo_of(dir.path());
        assert!(saved.ends_with(&format!("Call client{typed}\n")), "{saved}");
    }
}

#[test]
fn enter_still_accepts_when_it_changes_the_text() {
    let dir = listed();
    let cases = [
        (" +work", "<C-n><CR>", "Call client +work.acme"),
        (" +wor", "<CR>", "Call client +work"),
    ];
    for (typed, pressed, text) in cases {
        let mut model = typing(dir.path(), typed);
        keys(&mut model, pressed);
        assert_eq!(text_of(&model), text, "{typed}{pressed}");
        assert_eq!(todo_of(dir.path()), LIST, "{typed}{pressed}");
    }
}

#[test]
fn the_word_typed_with_text_after_it_is_accepted_only_when_glued() {
    let dir = listed();
    let mut model = typing(dir.path(), " x");
    keys(&mut model, "<Left>+work");
    assert_eq!(text_of(&model), "Call client +workx");
    keys(&mut model, "<CR>");
    assert_eq!(text_of(&model), "Call client +work x");
    assert_eq!(todo_of(dir.path()), LIST);
    let mut model = typing(dir.path(), " +work x");
    keys(&mut model, "<Left><Left>");
    assert_eq!(labels(&model).first().map(String::as_str), Some("+work"));
    keys(&mut model, "<CR>");
    assert!(model.edit.is_none());
}

#[test]
fn tab_on_the_word_typed_closes_the_popup_and_typing_goes_on() {
    let dir = listed();
    // Tab does something visible in INSERT mode, to tell an accept from a
    // key handed on to it.
    fs::write(
        dir.path().join("keys.toml"),
        "[insert]\ndelete_to_start = [\"<Tab>\"]\n",
    )
    .unwrap();
    let mut model = typing(dir.path(), " +work");
    keys(&mut model, "<Tab>");
    assert!(model.popup().is_none());
    assert_eq!(text_of(&model), "Call client +work");
    keys(&mut model, "x");
    assert!(model.popup().is_none());
    assert_eq!(text_of(&model), "Call client +workx");
    keys(&mut model, "<CR>");
    assert!(model.edit.is_none());
    assert!(todo_of(dir.path()).ends_with("Call client +workx\n"));
}

// Rebinding `<C-e>` in `[insert]` alone (not `[completion]`) wins
// quietly even with the popup open: the popup's own late default gives
// way to it, as the priority's `<C-a>`/`<C-x>` do (3zx4).
#[test]
fn an_insert_rebind_of_c_e_reaches_the_open_popup_quietly() {
    let dir = listed();
    fs::write(
        dir.path().join("keys.toml"),
        "[insert]\ndelete_to_start = [\"<C-e>\"]\n",
    )
    .unwrap();
    let mut model = typing(dir.path(), " +w");
    keys(&mut model, "<C-e>");
    assert_eq!(text_of(&model), "");
}

type Saved = (
    &'static str,
    &'static str,
    &'static str,
    Between,
    &'static str,
    &'static str,
);

/// (keys.toml, typed, keys, what comes between, keys after, saved line): a
/// replayed key that ends the word leaves the popup nothing to accept; a
/// paste or a gesture ends the keys waiting as a key matching nothing does,
/// a resize does not.
const SAVED: [Saved; 8] = [
    (
        "[insert]\ncommit = [\"<C-s>\"]\n\
         [completion]\naccept = [\"<Tab>\", \"<C-s>\"]\n",
        " +work",
        "<C-s>",
        None,
        "",
        "Call client +work",
    ),
    (
        "[completion]\nnext = [\"<Space>x\"]\n",
        " +w",
        "<Space><Tab><CR>",
        None,
        "",
        "Call client +w",
    ),
    (
        "[completion]\nnext = [\"<Space>xy\"]\n",
        " +w",
        "<Space>x<Tab><CR>",
        None,
        "",
        "Call client +w x",
    ),
    (
        "[completion]\nnext = [\"<Space>x\"]\n",
        " +w",
        "<Space>",
        Some(|| Msg::Paste("y".to_owned())),
        "<CR>",
        "Call client +w y",
    ),
    (
        "[completion]\nnext = [\"jx\"]\n",
        " +w",
        "j",
        Some(|| gesture(Gesture::Down(Button::Left))),
        "x<CR>",
        "xCall client +wj",
    ),
    (
        "[completion]\nnext = [\"<Space>x\"]\n",
        " +w",
        "<Space>",
        Some(|| gesture(Gesture::Wheel { up: false })),
        "x<CR><CR>",
        "Call client +work.acme",
    ),
    (
        "[completion]\nnext = [\"<Space>x\"]\n",
        " +w",
        "<Space>",
        Some(|| Msg::Resize(100, 30)),
        "x<CR><CR>",
        "Call client +work.acme",
    ),
    (
        "[completion]\nnext = [\"<Space>x\"]\n",
        " +w",
        "<Space>",
        None,
        "x<CR><CR>",
        "Call client +work.acme",
    ),
];

#[test]
fn a_rebound_commit_key_saves_on_the_word_typed() {
    for (toml, typed, pressed, between, after, saved) in SAVED {
        let dir = listed();
        fs::write(dir.path().join("keys.toml"), toml).unwrap();
        let mut model = typing(dir.path(), typed);
        keys(&mut model, pressed);
        if let Some(msg) = between {
            model.update(msg());
        }
        keys(&mut model, after);
        assert!(model.edit.is_none(), "{pressed}");
        assert_eq!(
            todo_of(dir.path()).lines().last(),
            Some(saved),
            "{pressed}"
        );
    }
    // (line, cursor, the keys waiting there, cell clicked, saved line with
    // `Z` typed after the click): the click lands on the text it was on.
    for (line, cursor, waiting, cell, saved) in [
        ("abcd", 0, "j", 2, "jabZcd"),
        ("abcd", 3, "j", 1, "aZbcjd"),
        ("abcd", 2, "jk", 2, "abjkZcd"),
        ("abcd", 2, "\u{301}", 3, "ab\u{301}cZd"),
        ("abcd", 1, "<Del>", 3, "acZd"),
        ("abcd", 1, "<Del>", 1, "aZcd"),
        ("abcd", 0, "<Del>", 0, "Zbcd"),
        ("abcd", 2, "<BS>", 2, "aZcd"),
        ("id:a bcd", 0, "j", 6, "j id:a bZcd"),
        ("id:a bcd", 0, "j", 0, "j Z id:a bcd"),
        ("ab id:a cd", 2, "<Space>", 9, "ab id:a cZd"),
        ("ab id:a cd", 2, "<Space>", 2, "abZ id:a cd"),
    ] {
        let dir = workdir(format!("{line}\n"));
        let toml = format!("[insert]\ndelete_to_start = [\"{waiting}x\"]\n");
        fs::write(dir.path().join("keys.toml"), toml).unwrap();
        let mut model = model_of(dir.path());
        keys(&mut model, "a<Home>");
        let (x, y) = model.field_cursor().unwrap();
        keys(
            &mut model,
            &format!("{}{waiting}", "<Right>".repeat(cursor)),
        );
        assert_eq!(text_of(&model), line, "{waiting} waits");
        click(&mut model, x + cell, y);
        keys(&mut model, "Z<CR>");
        let case = format!("{line} {cursor} {waiting} {cell}");
        assert_eq!(todo_of(dir.path()).trim_end(), saved, "{case}");
    }
}

#[test]
fn a_task_with_an_id_typed_as_a_prerequisite_is_saved_by_enter() {
    let dir = listed();
    let mut model = typing(dir.path(), " dep:parser");
    keys(&mut model, "<CR>");
    assert!(model.edit.is_none());
    assert!(todo_of(dir.path()).contains("Call client dep:parser\n"));
}

// The selection wraps.
#[test]
fn the_selection_wraps_round_the_list() {
    let dir = listed();
    let mut model = typing(dir.path(), " +w");
    keys(&mut model, "<Down>");
    assert_eq!(selected(&model), Some(1));
    keys(&mut model, "<Down>");
    assert_eq!(selected(&model), Some(0));
    keys(&mut model, "<Up>");
    assert_eq!(selected(&model), Some(1));
}

// Eight rows are shown, and the window follows the selection.
#[test]
fn at_most_eight_candidates_are_shown_and_the_window_scrolls() {
    let todo = (0..20)
        .fold(String::new(), |all, i| all + &format!("Task +p{i:02}\n"));
    let dir = workdir(&todo);
    let mut model = typing(dir.path(), " +p");
    let shown = |m: &Model, rows: usize| {
        m.popup().map(|p| {
            let (top, cands) = p.shown(rows);
            (top, cands.len())
        })
    };
    assert_eq!(labels(&model).len(), 20);
    assert_eq!(shown(&model, POPUP_ROWS), Some((0, POPUP_ROWS)));
    for _ in 0..POPUP_ROWS {
        keys(&mut model, "<Down>");
    }
    assert_eq!(shown(&model, POPUP_ROWS), Some((1, POPUP_ROWS)));
    assert_eq!(shown(&model, 3), Some((6, 3)));
    assert_eq!(model.popup().map(|p| p.top), Some(1));
    keys(&mut model, "<Up>");
    assert_eq!(selected(&model), Some(7));
}

// Files of the folder of the list.
#[test]
fn files_are_the_entries_of_the_folder_the_path_names() {
    let dir = listed();
    let root = dir.path();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/a.md"), "").unwrap();
    fs::write(root.join("docs/b c.pdf"), "").unwrap();
    fs::write(root.join("notes.md"), "").unwrap();
    fs::write(root.join(".hidden"), "").unwrap();
    // A name no `file:` word can hold is not offered.
    fs::write(root.join("docs/b\nc"), "").unwrap();
    // Only Linux takes a name that is not UTF-8.
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let bad = OsStr::from_bytes(b"b\xe9");
        fs::write(root.join("docs").join(bad), "").unwrap();
    }
    let rows: [(&str, &[&str]); 8] = [
        (" file:", &["docs/", "done.txt", "notes.md", "todo.txt"]),
        (" file:d", &["docs/", "done.txt"]),
        (" file:D", &[]),
        (" file:cs", &[]),
        (" file:.", &[".hidden"]),
        (" file:docs/", &["a.md", "b c.pdf"]),
        (" file:nope/", &[]),
        (" file:~/docs/a", &["a.md"]),
    ];
    for (typed, want) in rows {
        let model = typing(root, typed);
        assert_eq!(labels(&model), want, "{typed:?}");
    }
}

// The path is written encoded, and a folder opens its content.
#[test]
fn a_file_is_inserted_encoded_and_a_folder_opens_again() {
    let dir = listed();
    let root = dir.path();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/b c.pdf"), "").unwrap();
    let mut model = typing(root, " file:d");
    keys(&mut model, "<Tab>");
    assert_eq!(text_of(&model), "Call client file:docs/");
    assert_eq!(labels(&model), ["b c.pdf"]);
    keys(&mut model, "<Tab>");
    assert_eq!(text_of(&model), "Call client file:docs/b%20c.pdf");
    // A folder whose name the field holds in other characters opens too.
    for (typed, folder) in
        [(" file:e", "e\u{e01ef}"), (" file:f", "f\u{10ffa9}")]
    {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join("in.md"), "").unwrap();
        let mut model = typing(root, typed);
        keys(&mut model, "<Tab>");
        assert_eq!(labels(&model), ["in.md"], "{folder:?}");
    }
}

// Open tasks by text, smartcase, in file order.
#[test]
fn prerequisites_are_the_open_tasks_with_a_matching_text() {
    let dir = listed();
    let rows: [(&str, &[&str]); 3] = [
        (
            " dep:",
            &[
                "1  Write parser  +spec01",
                "2  Add CLI ls  +spec01",
                "3  Write docs  +spec01",
                "4  Write docs  +spec02  fri",
            ],
        ),
        (
            " dep:docs",
            &["3  Write docs  +spec01", "4  Write docs  +spec02  fri"],
        ),
        (" dep:Docs", &[]),
    ];
    for (typed, want) in rows {
        let model = typing(dir.path(), typed);
        assert_eq!(labels(&model), want, "{typed:?}");
    }
    // each task by its place in the list shown, else its line
    let mut model = model_of(dir.path());
    keys(&mut model, "/Write<CR>Ga dep:");
    let want = [
        "1  Write parser  +spec01",
        "line 2  Add CLI ls  +spec01",
        "2  Write docs  +spec01",
        "line 5  Call client",
    ];
    assert_eq!(labels(&model), want);
    // a task its own id does not find is offered, and linked by a new id
    let dir = workdir("A id:t\nB id:t\nC id:old/key\nD id:d\nE\nF\n");
    let all = ["1  A", "2  B", "3  C", "4  D", "5  E"];
    assert_eq!(labels(&typing(dir.path(), " dep:")), all);
    let mut model = model_of(dir.path());
    keys(&mut model, "Ga dep:C<Tab>");
    assert_eq!(text_of(&model), "F dep:t001");
}

// Not the task itself, what it waits for, or a cycle.
#[test]
fn a_prerequisite_may_not_close_a_cycle() {
    let dir = listed();
    let mut model = model_of(dir.path());
    keys(&mut model, "gga dep:");
    let want = [
        "3  Write docs  +spec01",
        "4  Write docs  +spec02  fri",
        "5  Call client",
    ];
    assert_eq!(labels(&model), want);
    let mut model = model_of(dir.path());
    keys(&mut model, "jjax dep:");
    assert_eq!(labels(&model).len(), 4);
    let mut model = model_of(dir.path());
    keys(&mut model, "ja dep:");
    assert_eq!(labels(&model).len(), 3);
    assert!(!labels(&model).iter().any(|l| l.starts_with("1  ")));
}

// A task without an id gets one when the line is
// written, in the same write.
#[test]
fn a_chosen_task_gets_its_id_on_commit_only() {
    let dir = listed();
    let mut model = typing(dir.path(), " dep:docs");
    keys(&mut model, "<Tab>");
    let text = text_of(&model);
    let id = text.rsplit("dep:").next().unwrap().to_owned();
    assert_eq!(id.len(), 4, "{text}");
    assert_eq!(todo_of(dir.path()), LIST);
    keys(&mut model, "<CR>");
    let lines: Vec<String> =
        todo_of(dir.path()).lines().map(str::to_owned).collect();
    assert_eq!(
        lines.get(2).map(String::as_str),
        Some(format!("Write docs +spec01 id:{id}").as_str())
    );
    assert_eq!(
        lines.get(4).map(String::as_str),
        Some(format!("Call client dep:{id}").as_str())
    );
}

// No id is written when the token is gone from the text.
#[test]
fn a_token_that_is_deleted_gives_no_id() {
    let dir = listed();
    let mut model = typing(dir.path(), " dep:docs");
    keys(&mut model, "<Tab> more");
    for _ in 0..16 {
        keys(&mut model, "<BS>");
    }
    keys(&mut model, "<CR>");
    let todo = todo_of(dir.path());
    assert!(todo.contains("\nWrite docs +spec01\n"), "{todo}");
}

// A chosen task is offered with its new id, and once the text
// waits for it, not again.
#[test]
fn a_prerequisite_with_a_new_id_is_offered_with_it() {
    let dir = listed();
    let mut model = typing(dir.path(), " dep:docs");
    keys(&mut model, "<Tab> dep:docs");
    assert_eq!(labels(&model), ["4  Write docs  +spec02  fri"]);
}

// A reading made while the popup is open keeps the selection on the
// same candidate.
#[test]
fn a_new_reading_keeps_the_selected_candidate() {
    let dir = listed();
    let mut model = typing(dir.path(), " +w");
    keys(&mut model, "<Down>");
    let more = format!("{LIST}Other +wab\n");
    fs::write(dir.path().join("todo.txt"), more).unwrap();
    reload(&mut model);
    assert_eq!(labels(&model), ["+wab", "+work", "+work.acme"]);
    assert_eq!(selected(&model), Some(2));
}

// When the selected candidate is gone the first one is selected.
#[test]
fn a_new_reading_selects_the_first_when_the_candidate_is_gone() {
    let dir = listed();
    let mut model = typing(dir.path(), " +w");
    keys(&mut model, "<Down>");
    let fewer = DONE.replace("+work.acme", "+elsewhere");
    fs::write(dir.path().join("done.txt"), fewer).unwrap();
    reload(&mut model);
    assert_eq!(labels(&model), ["+work", "+elsewhere"]);
    assert_eq!(selected(&model), Some(0));
}

// The `dep:` word being typed is not a prerequisite already.
#[test]
fn the_word_being_typed_does_not_hide_its_task() {
    let dir = listed();
    let model = typing(dir.path(), " dep:parser");
    assert_eq!(labels(&model), ["1  Write parser  +spec01"]);
}

// Smartcase asks for a capital letter (category Lu), and the typed
// text is never lowered.
#[test]
fn only_a_letter_of_category_lu_makes_dep_exact() {
    let dir =
        workdir("Task \u{2160} one\nTask \u{1c5}a\nTask \u{c9}t\u{e9}\n");
    let rows: [(&str, usize); 4] = [
        (" dep:\u{2160}", 0),
        (" dep:\u{1c5}", 0),
        (" dep:\u{c9}", 1),
        (" dep:\u{e9}t", 1),
    ];
    for (typed, want) in rows {
        let mut model = model_of(dir.path());
        press(&mut model, &format!("gga{typed}"));
        assert_eq!(labels(&model).len(), want, "{typed:?}");
    }
}

/// Ids that never come.
struct NoIds;

impl IdSource for NoIds {
    fn next(&self, _: usize) -> errs::Result<String> {
        Err(errs::Error::new(
            errs::Code::Io,
            errs::Fail::of(&std::io::Error::other("no randomness")),
        ))
    }
}

#[test]
fn an_id_that_cannot_be_made_leaves_the_word_and_says_why() {
    let dir = listed();
    let mut with = deps(dir.path(), alone());
    with.ids = Box::new(NoIds);
    let mut model = started(with);
    keys(&mut model, "Ga dep:docs<Tab>");
    assert_eq!(text_of(&model), "Call client dep:docs");
    assert_eq!(labels(&model), Vec::<String>::new());
    assert_eq!(model.message.text(), Some("no randomness"));
}

// No task that waits for the edited one, at any depth, is offered.
#[test]
fn nothing_that_waits_for_the_edited_task_is_offered() {
    // A chain of tasks, each waiting for the next; the last is edited.
    let chain = (0..4_000).fold(String::new(), |all, i| {
        all + &format!("Task {i} id:c{i} dep:c{}\n", i + 1)
    });
    let dir = workdir(&chain);
    let mut model = typing(dir.path(), " ");
    press(&mut model, "dep:");
    assert_eq!(labels(&model).len(), 0);
}

#[test]
fn the_ring_wraps_in_both_directions() {
    let rows = [(0, 1, 3, 1), (2, 1, 3, 0), (0, -1, 3, 2), (1, -1, 3, 0)];
    for (at, by, n, want) in rows {
        assert_eq!(ring(at, by, n), want, "{at} {by} {n}");
    }
    assert_eq!(ring(0, 0, 1), 0);
    assert_eq!(ring(0, -1, 0), 0);
}

// With text after the cursor the popup opens for the sigil just typed;
// that text does not filter. Accepting replaces the part before the cursor
// and puts a space before text that would run into the name. `back` moves
// the cursor left before `typed`.
#[test]
fn a_name_typed_before_other_text_is_completed() {
    let dir = listed();
    let tail = "Call client";
    let rows = [
        // (line, back, typed, first label, text after accepting)
        (" call bob", 3, "+", "+home", "call +home bob"),
        (" call bob", 3, "@", "@email", "call @email bob"),
        (" call bob", 3, "+w", "+work", "call +work bob"),
        (" call éa", 2, "+w", "+work", "call +work éa"),
        (
            " xy",
            2,
            "dep:",
            "1  Write parser  +spec01",
            "dep:parser xy",
        ),
    ];
    for (line, back, typed, first, want) in rows {
        let mut model = typing(dir.path(), line);
        keys(&mut model, &format!("{}{typed}", "<Left>".repeat(back)));
        let found = labels(&model);
        assert_eq!(found.first().map(String::as_str), Some(first), "{line}");
        keys(&mut model, "<Tab>");
        let text = text_of(&model);
        assert_eq!(text, format!("{tail} {want}"), "{line} {typed}");
    }
}

// Inside a word the popup opens for the sigil just typed and for nothing
// else: a move, a typo fixed in the middle of a name, or more typing after
// the popup was closed leave the line as it is.
#[test]
fn inside_a_name_only_the_sigil_typed_opens_the_popup() {
    let dir = listed();
    let rows = [
        ("a move", " +work", "<Left><Left>"),
        ("a typo fixed", " +wrk", "<Left><Left>o"),
        ("a move after it", " +wrk", "<Left><Left>o<Left>"),
        ("a deletion", " +wxork", "<Left><Left><Left><BS>"),
        ("a closed popup", " call bob", "<Left><Left><Left>+<Esc>w"),
        (
            "a move with it open",
            " call bob",
            "<Left><Left><Left>+<Left>",
        ),
    ];
    for (name, line, typed) in rows {
        let mut model = typing(dir.path(), line);
        keys(&mut model, typed);
        assert!(model.popup().is_none(), "{name}");
    }
    // The line is committed as typed, not completed.
    for (line, typed) in [(" +wrk", "o"), (" +work", "")] {
        let dir = listed();
        let mut model = typing(dir.path(), line);
        keys(&mut model, &format!("<Left><Left>{typed}<CR>"));
        assert!(todo_of(dir.path()).ends_with("Call client +work\n"));
    }
    // A deletion with the popup open keeps it following the word.
    let mut model = typing(dir.path(), " call bob");
    keys(&mut model, "<Left><Left><Left>+wo<BS>");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    keys(&mut model, "o");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    keys(&mut model, "<BS><BS>");
    assert_eq!(labels(&model).len(), 5);
    // Typed on, the popup narrows and accepting keeps the text after; a
    // paste narrows it as typing does.
    let mut model = typing(dir.path(), " call bob");
    keys(&mut model, "<Left><Left><Left>+wo");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    model.update(Msg::Paste("rk.".to_owned()));
    assert_eq!(labels(&model), ["+work.acme"]);
}

// A name after the cursor does not filter the candidates, and no space is
// added at the end of the line.
#[test]
fn the_text_after_the_cursor_does_not_filter() {
    let dir = listed();
    let mut model = typing(dir.path(), " zzz");
    keys(&mut model, "<Left><Left><Left>+");
    assert_eq!(labels(&model).len(), 5);
    let mut model = typing(dir.path(), " +w");
    keys(&mut model, "<Tab>");
    assert_eq!(text_of(&model), "Call client +work");
    // The cursor ends after the name and its space, before the next word.
    let mut model = typing(dir.path(), " call bob");
    keys(&mut model, "<Left><Left><Left>+<Tab>");
    let cursor = model.edit.as_ref().map(|d| d.field.chars(d.field.cursor()));
    assert_eq!(cursor, Some("Call client call +home ".chars().count()));
}

// A read-only token after the cursor keeps its own space.
#[test]
fn a_name_before_a_read_only_token_is_completed() {
    let dir = listed();
    let mut model = model_of(dir.path());
    keys(&mut model, "kA +w");
    assert_eq!(labels(&model), ["+work", "+work.acme"]);
    keys(&mut model, "<Tab>");
    assert_eq!(text_of(&model), "Write parser +spec01 +work id:parser");
}

type Row<'a> = (&'a str, &'a str, &'a [&'a str]);

// A word that is being completed stays so while it is edited: a typo that
// matches nothing, fixed again, and a folder taken, bring the popup back,
// before other text as at the end of the line.
#[test]
fn a_name_being_completed_goes_on_before_other_text() {
    let dir = listed();
    let root = dir.path();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/a.md"), "").unwrap();
    let rows: [Row<'_>; 4] = [
        ("+wo", "q<BS>", &["+work", "+work.acme"]),
        ("@em", "q<BS>", &["@email"]),
        ("file:d", "q<BS>", &["docs/", "done.txt"]),
        ("file:d", "<Tab>", &["a.md"]),
    ];
    for (typed, then, want) in rows {
        let lefts = "<Left>".repeat(3);
        for (line, back) in [(" call bob", lefts.as_str()), (" ", "")] {
            let mut model = typing(root, line);
            keys(&mut model, &format!("{back}{typed}{then}"));
            assert_eq!(labels(&model), want, "{line:?} {typed} {then}");
        }
    }
}

// Typing in front of a word opens the popup for a sigil only, and a
// letter is no sigil.
#[test]
fn a_letter_typed_in_front_of_a_word_does_not_open_a_popup() {
    let dir = workdir("xyz\n");
    let mut model = model_of(dir.path());
    press(&mut model, "Idu");
    assert_eq!(text_of(&model), "duxyz");
    assert!(model.popup().is_none());
}

#[test]
fn a_reload_keeps_the_selection_on_the_same_task_to_wait_for() {
    let rest = "Alpha\nBravo due:2026-09-30\nTwin +a\nTwin +b\n\
        Pay due:2026-10-01\nPay due:2026-10-05\nSame\nSame\nCharlie\n";
    let dir = workdir(rest);
    let mut model = typing(dir.path(), " dep:");
    keys(&mut model, "<Down>");
    assert_eq!(selected(&model), Some(1));
    let chosen = |m: &Model| m.popup().map(|p| p.cands[p.at].label.clone());
    assert_eq!(chosen(&model).as_deref(), Some("2  Bravo  tomorrow"));
    // A line above renumbers the tasks: the selected one stays, and so
    // does the second of each pair of twins that differ by a tag, by the
    // due date or by nothing, since the line is what is followed.
    let mut above = String::new();
    for (down, label) in [
        ("", "3  Bravo  tomorrow"),
        ("<Down><Down>", "6  Twin  +b"),
        ("<Down><Down>", "9  Pay  mon"),
        ("<Down><Down>", "12  Same"),
    ] {
        above.push_str("Top\n");
        fs::write(dir.path().join("todo.txt"), format!("{above}{rest}"))
            .unwrap();
        keys(&mut model, down);
        reload(&mut model);
        assert_eq!(chosen(&model).as_deref(), Some(label));
    }
}

#[test]
fn only_the_open_tasks_of_the_list_are_offered_as_prerequisites() {
    let dir = workdir("Open one\nx 2026-09-01 Done one\nOpen two\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-02 Archived\n").unwrap();
    let model = typing(dir.path(), " dep:");
    // The last task is the one being edited.
    assert_eq!(labels(&model), ["1  Open one"]);
}

#[test]
fn the_names_follow_the_files() {
    let dir = workdir("A +one\n");
    let mut model = typing(dir.path(), " +");
    assert_eq!(labels(&model), ["+one"]);
    fs::write(dir.path().join("todo.txt"), "A +one +two\n").unwrap();
    reload(&mut model);
    assert_eq!(labels(&model), ["+one", "+two"]);
}

#[test]
fn a_new_day_changes_the_due_dates_of_the_candidates() {
    let dir = workdir("Pay due:2026-09-30\nB\n");
    let now = Rc::new(Cell::new(instant(NOW)));
    let mut d = deps(dir.path(), Config::default());
    let clock = Rc::clone(&now);
    d.now = Box::new(move || clock.get());
    let mut model = started(d);
    press(&mut model, "Ga dep:");
    assert_eq!(labels(&model), ["1  Pay  tomorrow"]);
    keys(&mut model, "<BS>");
    now.set(instant("2026-10-01T09:00:00Z"));
    keys(&mut model, ":");
    assert_eq!(labels(&model), ["1  Pay  1d late"]);
}

/// A list whose first task offers ten names, the last one wide.
const NAMES: &str = "n +a1 +a2 +a3 +b1 +b2 +b3 +b4 +b5 +b6 \
    +cccccccccccccccccccccccccccccccc\nf1\nf2\nf3\nf4\nf5\n";

// The popup goes below the text cursor with what fits there, above it
// when that holds more and not all fits below, and keeps inside the
// screen, at half of its width at most.
#[test]
fn the_popup_goes_where_its_candidates_fit() {
    let long = "xxxxxxxxxxxxxxxxxxxxxxxxxx";
    let cases = [
        // (rows of the screen, keys, typed, x, y, width, height)
        (14, "", " +", (6, 5, 20, 7)),
        (14, "G", " +", (6, 1, 20, 8)),
        (14, "G", " +a", (6, 6, 3, 3)),
        (12, "jj", " +", (6, 1, 20, 5)),
        (12, "jj", " +a", (6, 7, 3, 3)),
        (14, "G", &format!("{long} +"), (20, 1, 20, 8)),
    ];
    for (rows, go, typed, (x, y, w, h)) in cases {
        let dir = workdir(NAMES);
        let mut model = model_of(dir.path());
        model.update(Msg::Resize(40, rows));
        press(&mut model, go);
        press(&mut model, &format!("o{typed}"));
        let want = Rect::new(x, y, w, h);
        assert_eq!(model.popup_rect(), Some(want), "{rows} {go:?} {typed:?}");
    }
}

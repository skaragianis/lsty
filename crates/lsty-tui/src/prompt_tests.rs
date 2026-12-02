use std::{fs, path::Path};

use lsty_core::{
    config::{Config, Hidden},
    theme::Slot,
};

use crate::{
    field::Field,
    model::Model,
    msg::Msg,
    prompt::matching,
    test_util::{
        alone, deps, keys, press, reload, screen, started, todo_of, workdir,
    },
};

const LIST: &str = "A +home @phone\nB +work\nC +work.acme @email\nD owner:bob dep:a1\nE id:a1 owner:amy dep:a1\nF +a|b\n";

fn model_of(dir: &Path) -> Model {
    started(deps(dir, alone()))
}

fn text_of(model: &Model) -> String {
    model.line.as_ref().map_or_default(|l| l.field.text())
}

fn pool(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The pool, the word, the candidates.
type Row = (
    &'static [&'static str],
    &'static str,
    &'static [&'static str],
);

const MATCHES: [Row; 25] = [
    (&["+ΑΣ", "+ΑΣΑ"], "+ασ", &["+ΑΣ", "+ΑΣΑ"]),
    (&["+ΑΣΑ"], "+ΑΣ", &["+ΑΣΑ"]),
    (&["+ix", "+İy"], "+İ", &["+ix", "+İy"]),
    (&["+work", "+home"], "+w", &["+work"]),
    (&["+work", "+Work"], "+w", &["+Work", "+work"]),
    (&["+work", "+work", "+w"], "+w", &["+w", "+work"]),
    (&["+home"], "+zzz", &[]),
    (&["+work.acme", "+work"], "", &["+work", "+work.acme"]),
    (&["é:", "É:", "e:"], "é", &["É:", "é:"]),
    (&["@people.russ", "@phone"], "@r", &["@people.russ"]),
    (&["+a.work", "+work", "+home"], "+w", &["+work", "+a.work"]),
    (&["+work/q3", "+work.Q4"], "+q", &["+work.Q4", "+work/q3"]),
    (&["+people.russ"], "@r", &[]),
    (&["+people.russ"], "+peo.r", &[]),
    (&["file:docs/x"], "file:x", &[]),
    (&["+work.acme"], "+cme", &["+work.acme"]),
    (
        &["+work", "+network", "+ork", "+a.ork"],
        "+ork",
        &["+ork", "+a.ork", "+network", "+work"],
    ),
    (&["@work", "+work"], "+ork", &["+work"]),
    (&["+work"], "+orks", &[]),
    (&["+work"], "+WORK!", &[]),
    (
        &["+Work", "+x.ORK", "+hork"],
        "+ORK",
        &["+x.ORK", "+Work", "+hork"],
    ),
    (&["+LSTY-rs", "+lsty"], "+lsty", &["+lsty", "+LSTY-rs"]),
    (&["+日本語", "+日本"], "+本", &["+日本", "+日本語"]),
    (&["due:", "owner:", "id:"], "ue", &["due:"]),
    (&["sort", "resort", "set"], "ort", &["resort", "sort"]),
];

#[test]
fn candidates_match_without_case_in_byte_order_once_each() {
    for (words, word, want) in MATCHES {
        assert_eq!(matching(&pool(words), word), pool(want), "{word}");
    }
}

#[test]
fn the_word_under_the_cursor_is_found_and_replaced() {
    let mut field = Field::new("+work +h more");
    for _ in 0..4 {
        field.act(lsty_core::keys::Action::CursorLeft);
    }
    let (from, to) = field.word_span();
    assert_eq!(field.slice(from, to), "more");
    field.replace(from, to, "+home");
    assert_eq!(field.text(), "+work +h +home");
    assert_eq!(field.word_span(), (9, 14));
}

#[test]
fn the_cursor_sits_after_the_label_and_the_text() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    assert_eq!(model.cursor_at(), None);
    press(&mut model, "gd");
    assert_eq!(model.cursor_at(), Some((9, 23)));
    press(&mut model, "fri");
    assert_eq!(model.cursor_at(), Some((12, 23)));
    keys(&mut model, "<Esc>gt");
    assert_eq!(model.cursor_at(), Some((9, 23)));
    press(&mut model, "漢");
    assert_eq!(model.cursor_at(), Some((11, 23)));
}

#[test]
fn escape_or_c_g_closes_the_prompt_and_writes_nothing() {
    for cancel in ["<Esc>", "<C-g>"] {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        keys(&mut model, &format!("gtx{cancel}"));
        assert!(model.line.is_none(), "{cancel}");
        assert_eq!(model.mode().as_str(), "normal", "{cancel}");
        assert_eq!(todo_of(dir.path()), LIST, "{cancel}");
    }
}

#[test]
fn a_count_over_an_archived_task_opens_no_prompt() {
    let dir = workdir("Buy\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let config = Config {
        hidden_tasks: vec![Hidden::Later],
        ..alone()
    };
    let mut model = started(deps(dir.path(), config));
    press(&mut model, "2gd");
    let lines = screen(&model, 80, 24);
    assert!(model.line.is_none(), "{lines:?}");
    assert_eq!(
        model.message.text(),
        Some("some are archived — nothing changed")
    );
}

#[test]
fn another_key_closes_the_list_and_keeps_the_word() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "gt+w<Tab>");
    assert_eq!(text_of(&model), "+work");
    press(&mut model, "x");
    assert_eq!(text_of(&model), "+workx");
    let lines = screen(&model, 80, 24);
    assert!(
        lines.get(22).is_some_and(|l| !l.contains("+work.acme")),
        "{lines:?}"
    );
}

#[test]
fn the_untag_candidates_are_the_tokens_of_the_prompts_tasks() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "gT<Tab>");
    assert_eq!(text_of(&model), "+home");
    keys(&mut model, "<S-Tab>");
    assert_eq!(text_of(&model), "");
    keys(&mut model, "<S-Tab>");
    assert_eq!(text_of(&model), "@phone");
    // A `dep:` word shows its task (a done one without a number), and is
    // still what the text takes.
    let dir = workdir("A id:a1\nB dep:a1 dep:o1\n");
    fs::write(dir.path().join("done.txt"), "x Old id:o1\n")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut model = model_of(dir.path());
    keys(&mut model, "jgT<Tab>");
    assert_eq!(text_of(&model), "dep:a1");
    let comp = model.line.as_ref().and_then(|l| l.comp.as_ref());
    let shown = comp.map_or_default(|c| c.spans(80));
    let texts: Vec<&str> = shown.iter().map(|s| s.text.as_ref()).collect();
    assert_eq!(texts, ["1  A", "  ", "Old"]);
    // A reload that changes a task closes the menu, which shows its old text.
    fs::write(dir.path().join("todo.txt"), "A2 id:a1\nB dep:a1 dep:o1\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    assert!(model.line.as_ref().is_some_and(|l| l.comp.is_none()));
}

#[test]
fn the_prompts_know_a_name_before_its_punctuation() {
    let dir = workdir("Ship it for +work.\n");
    let mut model = model_of(dir.path());
    keys(&mut model, "gT<Tab>");
    assert_eq!(text_of(&model), "+work");
    keys(&mut model, "<Esc>");
    keys(&mut model, "gt+work<CR>");
    assert_eq!(todo_of(dir.path()), "Ship it for +work.\n");
    keys(&mut model, "gT+work<CR>");
    assert_eq!(todo_of(dir.path()), "Ship it for\n");
}

#[test]
fn nothing_completes_a_date() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "gdt<Tab>");
    assert_eq!(text_of(&model), "t");
}

#[test]
fn the_tag_prompt_cuts_words_where_completion_does() {
    let dir = workdir("A\n");
    let mut model = model_of(dir.path());
    keys(&mut model, "gt+a\u{a0}b<CR>");
    assert_eq!(todo_of(dir.path()), "A +a\u{a0}b\n");
}

#[test]
fn the_tag_prompt_keeps_a_no_break_space_at_the_edge_of_its_text() {
    let dir = workdir("A\n");
    let mut model = model_of(dir.path());
    keys(&mut model, "gt+a\u{a0}<CR>");
    assert_eq!(todo_of(dir.path()), "A +a\u{a0}\n");
}

/// The candidates the prompt offers after `tabs` presses of the tab key
/// with the five names `+aa` to `+ee` to pick from, in `w` cells.
fn offered(tabs: usize, w: usize) -> Vec<(String, Option<Slot>)> {
    let dir = workdir("A +aa +bb +cc +dd +ee\n");
    let mut model = model_of(dir.path());
    keys(&mut model, &format!("gt+{}", "<Tab>".repeat(tabs)));
    let comp = model.line.as_ref().and_then(|l| l.comp.as_ref());
    let spans = comp.map_or_default(|c| c.spans(w));
    spans
        .into_iter()
        .map(|s| (s.text.into_owned(), s.slot))
        .collect()
}

#[test]
fn the_candidate_in_the_text_is_marked_among_those_offered() {
    let (text, selected) = (Some(Slot::Project), Some(Slot::Selection));
    let gap = || ("  ".to_owned(), None);
    let name = |n: &str, slot| (n.to_owned(), slot);
    let want = vec![
        name("+aa", text),
        gap(),
        name("+bb", text),
        gap(),
        name("+cc", selected),
        gap(),
        name("+dd", text),
        gap(),
        name("+ee", text),
    ];
    assert_eq!(offered(3, 80), want);
}

#[test]
fn the_candidates_offered_start_where_the_one_in_the_text_still_fits() {
    // Names are three cells wide, with two cells between them; the line
    // keeps one cell for an ellipsis unless the last one is in the text.
    for (tabs, w, first) in [
        (5, 13, "+cc"),
        (5, 12, "+dd"),
        (3, 14, "+aa"),
        (3, 13, "+bb"),
        (1, 3, "+aa"),
    ] {
        let shown = offered(tabs, w);
        let head = shown.first().map(|(t, _)| t.as_str());
        assert_eq!(head, Some(first), "{tabs} {w}");
    }
}

/// The message after `keys` over the tasks `A` and `B` in `w` cells.
fn said(w: u16, keys_typed: &str) -> Option<String> {
    let dir = workdir("A\nB\n");
    let mut model = model_of(dir.path());
    model.update(Msg::Resize(w, 24));
    keys(&mut model, keys_typed);
    model.message.text().map(str::to_owned)
}

#[test]
fn many_tasks_are_counted_when_their_messages_do_not_fit_the_status_line() {
    // The message is 24 cells; the status line keeps 25 and two spare.
    let message = "1 tagged +x; 2 tagged +x";
    assert_eq!(said(42, "Vjgt+x<CR>").as_deref(), Some(message));
    assert_eq!(said(41, "Vjgt+x<CR>").as_deref(), Some("2 tasks changed"));
    let some = said(41, "gt+x<CR>Vjgt+x<CR>");
    assert_eq!(some.as_deref(), Some("1 task changed; 1 task unchanged"));
    // Changing none, they say why, whatever the room, and so does `.`.
    let none = "1 already has +x; 2 already has +x";
    assert_eq!(said(41, "Vjgt+x<CR>Vjgt+x<CR>").as_deref(), Some(none));
    assert_eq!(said(41, "Vjgt+x<CR>.").as_deref(), Some(none));
}

#[test]
fn one_task_keeps_its_message_however_long() {
    let name = format!("+{}", "x".repeat(60));
    let said = said(40, &format!("gt{name}<CR>"));
    assert_eq!(said, Some(format!("1 tagged {name}")));
}

/// The keys typed in the search, and its text after them.
const SEARCH_COMPLETES: [(&str, &str); 27] = [
    ("/-file:to<Tab>", "-file:todo.txt"),
    ("/+a<Tab>", "+\"a|b\""),
    ("/+a|file:to<Tab>", "+a|file:todo.txt"),
    ("/+w<Tab>", "+work"),
    ("/+w<Tab><Tab>", "+work.acme"),
    ("/@e<Tab>", "@email"),
    ("/fix +h<Tab>", "fix +home"),
    ("/is:do<Tab>", "is:doing"),
    ("/ope<Tab>", "ope"),
    ("/i<Tab>", "is:archived"),
    ("/IS:LA<Tab>", "is:later"),
    ("/owner:<Tab>", "owner:amy"),
    ("/owner:<Tab><Tab>", "owner:bob"),
    ("/-owner:b<Tab>", "-owner:bob"),
    ("/+a|OWNER:b<Tab>", "+a|owner:bob"),
    ("/DEP:<Tab>", "dep:a1"),
    ("/\"owner:<Tab>", "\"owner:"),
    ("/<Tab>", ""),
    ("/-+h<Tab>", "-+home"),
    ("/-+h<Home><Tab>", "-+home"),
    ("/-<Tab>", "-"),
    ("/\"fix lo<Tab>", "\"fix lo"),
    ("/\"fix\" +h<Tab>", "\"fix\" +home"),
    ("/+home|+w<Tab>", "+home|+work"),
    ("/is:done|is:la<Tab>", "is:done|is:later"),
    ("/+h|+w<Left><Left><Left><Tab>", "+home|+w"),
    ("/+ho|+w<Left><Left><Left><Left><Tab>", "+home|+w"),
];

#[test]
fn the_search_completes_the_alternative_under_the_cursor() {
    let dir = workdir(LIST);
    for (typed, want) in SEARCH_COMPLETES {
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(text_of(&model), want, "{typed}");
    }
}

/// The keys typed on the `:` line, and its text after them.
const COMMAND_COMPLETES: [(&str, &str); 28] = [
    (":ls file:to<Tab>", "ls file:todo.txt"),
    (":ls --filter=-file:to<Tab>", "ls --filter=-file:todo.txt"),
    (":ls +a|file:to<Tab>", "ls +a|file:todo.txt"),
    (":ls 'say \"hi' +h<Tab>", "ls 'say \"hi' +home"),
    (":ls --filter=\"+a|+h<Tab>", "ls --filter=\"+a|+h"),
    (":ls +h<Tab>", "ls +home"),
    (":ls is:do<Tab>", "ls is:doing"),
    (":ls i<Tab>", "ls is:archived"),
    (":ls owner:b<Tab>", "ls owner:bob"),
    (":ls --filter=+a|owner:b<Tab>", "ls --filter=+a|owner:bob"),
    (":ls --filter='x owner:b<Tab>", "ls --filter='x owner:b"),
    (":ls ope<Tab>", "ls ope"),
    (":ls -+h<Tab>", "ls -+home"),
    (":ls +home|+w<Tab>", "ls +home|+work"),
    (":lsprj is:done|is:la<Tab>", "lsprj is:done|is:later"),
    (":ls --filter is:la<Tab>", "ls --filter is:later"),
    (":ls --filter=-+h<Tab>", "ls --filter=-+home"),
    (":ls --filter=+a|is:la<Tab>", "ls --filter=+a|is:later"),
    (":next --filter=@e<Tab>", "next --filter=@email"),
    (":ls --fil<Tab>", "ls --filter"),
    (":ls \"fix i<Tab>", "ls \"fix i"),
    (":ls --filter \"+a i<Tab>", "ls --filter \"+a i"),
    (":ls --filter='+a i<Tab>", "ls --filter='+a i"),
    (":add x i<Tab>", "add x i"),
    (":add x -+h<Tab>", "add x -+h"),
    (":add x +h<Tab>", "add x +home"),
    (":add X +a<Tab>", "add X +a|b"),
    (":ls +a<Tab>", "ls +\"a|b\""),
];

#[test]
fn the_command_line_completes_filter_terms_as_the_search_does() {
    let dir = workdir(LIST);
    for (typed, want) in COMMAND_COMPLETES {
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(text_of(&model), want, "{typed}");
    }
}

/// The search popup names tasks by the places of the list it filters now.
#[test]
fn the_search_popup_names_places_as_the_list_filters() {
    let (_dir, mut model) = crate::test_util::workdir_model(
        "Z\nA dep:p\nP id:p dep:q\nQ id:q dep:p\n",
        alone(),
    );
    keys(&mut model, "/dep:<Tab>");
    let popup = |m: &Model| screen(m, 80, 12)[10].clone();
    assert_eq!(popup(&model), "id:p  P  2  Q");
}

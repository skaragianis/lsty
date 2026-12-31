use std::{fs, ops::Range, path::Path};

use lsty_cli::Places;
use lsty_core::{
    config::{Config, Hidden},
    errs::{self, After, Before, Call, Clause, Lsty, Nr, Show, Shown, Verb},
    theme::Slot,
};

use crate::{
    field::Field,
    hint::Hint,
    model::Model,
    msg::{Gesture, Msg},
    prompt::matching,
    test_util::{
        Between, alone, deps, gesture, keys, press, reload, screen, started,
        todo_of, workdir,
    },
};

const LIST: &str = "A +home @phone\nB +work\nC +work.acme @email\nD owner:bob dep:a1\nE id:a1 owner:amy dep:a1\nF +a|b\nG \u{301}k:v +home @k\n";

fn model_of(dir: &Path) -> Model {
    started(deps(dir, alone()))
}

fn text_of(model: &Model) -> String {
    model
        .line
        .as_ref()
        .map_or_default(|l| l.field.text().to_owned())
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
    let span = field.word_span();
    assert_eq!(field.slice(span.clone()), "more");
    field.splice(span, "+home");
    assert_eq!(field.text(), "+work +h +home");
    let Range { start, end } = field.word_span();
    assert_eq!(field.chars(start)..field.chars(end), 9..14);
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
    // A name that is not UTF-8 is not offered: the word would be another.
    let dir = workdir(b"A +a\xe2\x80\xa8b +caf\xe9 @z\n");
    let mut model = model_of(dir.path());
    keys(&mut model, "gT<Tab>");
    assert_eq!(text_of(&model), "+a\u{2028}b");
    keys(&mut model, "<Tab>");
    assert_eq!(text_of(&model), "@z");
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
    assert_eq!(todo_of(dir.path()), "Ship it for.\n");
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
    said_of("A\nB\n", w, keys_typed)
}

/// `list` is the todo file, then `|` and the done file when there is one.
fn said_of(list: &str, w: u16, keys_typed: &str) -> Option<String> {
    let (todo, done) = list.split_once('|').unwrap_or((list, ""));
    let dir = workdir(todo);
    if !done.is_empty() {
        fs::write(dir.path().join("done.txt"), done)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let shown = Config {
        hidden_tasks: vec![Hidden::Later],
        ..alone()
    };
    let config = if done.is_empty() { alone() } else { shown };
    let mut model = started(deps(dir.path(), config));
    model.update(Msg::Resize(w, 24));
    keys(&mut model, keys_typed);
    model.message.text().map(str::to_owned)
}

const HIDDEN: &str = "2 tasks changed; hides at the next key or in 2 seconds";
const CLAIMED: &str = "A\nB started:2026-09-29T0800Z owner:agent1\n";

const FIVE: &str = "A\nB\nC\nD\nE\n";
const HALF_DONE: &str = "A\nx 2026-09-29 B\nC\n";
const ALL_DONE: &str =
    "x 2026-09-29 A\nx 2026-09-29 B\nx 2026-09-29 C id:cccc\n";

const DUE_CLAIMED: &str =
    "A started:2026-09-29T0800Z owner:agent1 due:2026-09-29\nB\n";

/// Two tasks that wait for each other.
const LOOPED: &str = "A id:a dep:w\nB id:w dep:a\n";

/// A task a `do` passes over.
const PASSED_OVER: &str = "x 2026-09-01 E wontdo:true\nB\n";

type Counted = (&'static str, &'static str, &'static str);

/// The list, the keys and the message they leave, in a narrow window.
const COUNTED: &[Counted] = &[
    // a task of only tags is named by them
    ("+proj id:k\n", "x", "1 done: +proj id:k"),
    ("+proj id:k\n", "xu", "undid: 1 done: +proj id:k"),
    ("+proj id:k\n", "xu<C-r>", "redid: 1 done: +proj id:k"),
    // a twin's hint names the row the key acted on, and its step gives
    // that row a new id, after which the move goes through
    (
        "C|x 2026-12-01 A id:k\nx 2026-12-01 B id:k\n",
        "jx",
        "id:k is on 2 lines, also on 3 \u{2014} :id 2 gives one a new id",
    ),
    (
        "C|x 2026-12-01 A id:k\nx 2026-12-01 B id:k\n",
        "jx:id 2<CR>x",
        "2 reopened as 2",
    ),
    // one no row shows by its line, never the twin a row shows
    (
        "C|x 2026-12-01 A id:k\nx 2026-12-01 B id:k\n",
        "/A<CR>:reopen done:2<CR>",
        "id:k is on 2 lines, also on 1 \u{2014} <Esc>, then :id done:2 gives one a new id",
    ),
    // twins no row shows: the hint names what brings them into view
    (
        "x 2026-12-01 A id:k t:2099-01-01\nx 2026-12-01 B id:k\nC\n",
        ":set hidden_tasks=later,archive,done<CR>:reopen id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then the Done and \
         Later switches in [5] Filters show line 1",
    ),
    // a task no row shows and no id finds: the step that shows it in
    // place of a command that could not be typed, and after it the command
    (
        "A id:a\ndep:a\n",
        "/A<CR>dd",
        "line 2 would be empty, not shown \u{2014} gc shows it",
    ),
    (
        "A id:a\ndep:a\n",
        "/A<CR>ddgcdd",
        "2 would be empty \u{2014} use :del 2",
    ),
    (
        "A id:a\nx 2026-09-01 dep:a\n",
        ":set hidden_tasks=done<CR>dd",
        "line 2 would be empty, not shown \u{2014} the Done switch in [5] \
         Filters shows it",
    ),
    // turning the switch on leaves the search: then only `gc` is said
    (
        "A id:a\nx 2026-09-01 dep:a\n",
        ":set hidden_tasks=done<CR>/A<CR>dd:set hidden_tasks=<CR>dd",
        "line 2 would be empty, not shown \u{2014} gc shows it",
    ),
    // a row the key before left marked, gone once the refusal is read
    (
        "A\nB id:b\n",
        ":set hidden_tasks=blocked<CR>:dep 1 on 2<CR>x",
        "task line 1 is blocked by 1 (B), not shown \u{2014} the Blocked \
         switch in [5] Filters shows it",
    ),
    // one an id finds is named by it
    (
        "A id:z\nB id:b\n",
        ":set hidden_tasks=blocked<CR>:dep 1 on 2<CR>x",
        "task id:z is blocked by 1 (B) \u{2014} finish what it waits for \
         first, or use :do id:z --ignore-blocked",
    ),
    // a task the step would take the `dep:` off
    (
        "A id:a dep:old/key\nB id:old/key dep:a t:2099-01-01\n",
        ":set hidden_tasks=later<CR>t",
        "task 1 is blocked by line 2 (B) (dependency cycle), not shown \
         \u{2014} the Later switch in [5] Filters shows it",
    ),
    // VISUAL and an open line take neither `gc` nor a switch: one `<Esc>`
    // first for each, but one for both where the `:` line closes
    (
        "A id:a\ndep:a\n",
        "/A<CR>Vd",
        "line 2 would be empty, not shown \u{2014} <Esc>, then gc shows it",
    ),
    (
        "A id:a dep:old/key\nB id:old/key dep:a t:2099-01-01\n",
        ":set hidden_tasks=later<CR>Vt",
        "task 1 is blocked by line 2 (B) (dependency cycle), not shown \
         \u{2014} <Esc>, then the Later switch in [5] Filters shows it",
    ),
    (
        "A id:k\nB id:k\nC\n",
        "/C<CR>V:dep on id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then gc shows line 1",
    ),
    (
        "A id:k\nB id:k\nC\n",
        "/C<CR>gtdep:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then gc shows line 1",
    ),
    (
        "A id:k\nB id:k\nC\n",
        "/C<CR>Vgtdep:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc><Esc>, then gc shows line 1",
    ),
    // the refusal names the lines that stay, not another one selected
    (
        "Fix +A id:b\nTwo +A id:b\nOld id:b\n",
        ":set auto_archive<CR>/+A<CR>:untag 1 +A<CR>2x",
        "id:b is on 2 lines, also on line 3 \u{2014} gc shows line 1",
    ),
    // from [2] one `<Esc>` leaves the panel and one ends VISUAL
    (
        "A id:a\ndep:a\n",
        "/A<CR>V<Esc>zi<C-w>2gvdd",
        "line 2 would be empty, not shown \u{2014} <Esc><Esc>, then gc shows it",
    ),
    (
        "A id:k\nB id:k\nC\n",
        "/C<CR>V<Esc>zi<C-w>2gvgtdep:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc><Esc><Esc>, then gc shows line 1",
    ),
    // a field takes `gc` as text
    (
        "A id:k\nB id:k\nC\n",
        "/C<CR>A dep:k<Esc>",
        "id:k is on 2 lines \u{2014} <C-g>, then gc shows line 1",
    ),
    // every switch that hides the first twin is named, Later before Blocked
    (
        "A id:k t:2099-01-01 dep:q\nx 2026-12-01 B id:k\nQ id:q\n",
        ":set hidden_tasks=later,blocked,done<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then the Later and \
         Blocked switches in [5] Filters show line 1",
    ),
    // the switches and the search: `gc` and each switch, but not the one
    // of a category the search asks for, which `gc` drops
    (
        "x 2026-12-01 A id:k\nx 2026-12-01 B id:k\nC\n",
        ":set hidden_tasks=done<CR>/C<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then gc and the Done \
         switch in [5] Filters show line 1",
    ),
    (
        "x 2026-12-01 A id:k\nx 2026-12-01 B id:k\nC\n",
        ":set hidden_tasks=done<CR>/is:done C<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then gc and the Done \
         switch in [5] Filters show line 1",
    ),
    (
        "A id:k t:2099-01-01 dep:q\nB id:k t:2099-01-01\nQ id:q\n",
        ":set hidden_tasks=later,blocked<CR>/Q<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then gc and the Later \
         and Blocked switches in [5] Filters show line 1",
    ),
    // a category the search asks for keeps its switch out while the search
    // matches
    (
        "x 2026-12-01 A id:k t:2099-01-01\nx 2026-12-01 B id:k t:2099-01-01\n",
        ":set hidden_tasks=done,later<CR>/is:done<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then the Later switch \
         in [5] Filters shows line 1",
    ),
    // a lone task hidden by both names both, and so does the line acted
    // on beside a twin a row shows
    (
        "A id:a\nx 2026-09-01 dep:a\n",
        ":set hidden_tasks=done<CR>/A<CR>dd",
        "line 2 would be empty, not shown \u{2014} gc and the Done switch in \
         [5] Filters show it",
    ),
    (
        "x 2026-12-01 A id:k\nB id:k\n",
        ":set auto_archive<CR>:set hidden_tasks=later<CR>/-is:later<CR>j\
         gtt:2099-01-01<CR>x",
        "id:k is on 2 lines, also on 1 \u{2014} gc and the Later switch in \
         [5] Filters show line 2",
    ),
    (
        "x 2026-12-01 A id:k\nB id:k\nD\n",
        ":set hidden_tasks=<CR>/D<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then gc shows line 1",
    ),
    // an id looked up acts on no line: the hint is of the first line `:id`
    // can take, though the first twin has no row and another has
    (
        "x 2026-12-01 A id:k\nB id:k\nD\n",
        ":set hidden_tasks=<CR>/B<CR>:do id:k<CR>",
        "id:k is on 2 lines \u{2014} <Esc>, then :id 1 gives one a new id",
    ),
    // nor of one whose new id would close a loop, be it the only row
    (
        "A dep:bzzn id:a\nB id:a\n",
        ":start id:a<CR>",
        "id:a is on 2 lines \u{2014} <Esc>, then :id 2 gives one a new id",
    ),
    (
        "A dep:bzzn id:a\nx 2026-12-01 B id:a\nD\n",
        ":set hidden_tasks=done<CR>/-D<CR>:start id:a<CR>",
        "id:a is on 2 lines \u{2014} <Esc>, then the Done switch in [5] \
         Filters shows line 2",
    ),
    // the line the key acted on has no row, another twin has: the hint is
    // of the line acted on, never of the twin a row shows
    (
        "A id:k\nB id:k\n",
        ":set auto_archive<CR>/-is:doing<CR>tx",
        "id:k is on 2 lines, also on 1 \u{2014} gc shows line 1",
    ),
    (
        "x 2026-12-01 A id:k\nB id:k\nC\n",
        ":set auto_archive<CR>:set hidden_tasks=done,later<CR>gtt:2099-01-01\
         <CR>x",
        "id:k is on 2 lines, also on line 1 \u{2014} the Later switch in [5] \
         Filters shows line 2",
    ),
    // the line the key acted on is a row, and its copy in done.txt an
    // interrupted move: the hint is of the first other twin, not of the
    // others a step beside it would show
    (
        "Alpha id:b\nBlocker id:b\n|x 2026-09-29 Alpha id:b\n",
        ":set auto_archive<CR>/Alpha<CR>x",
        "id:b is on 2 lines, also on line 2 \u{2014} gc shows line 2",
    ),
    (
        "B id:b t:2099-01-01\nAlpha id:b\nC id:b\n|x 2026-09-29 C id:b\n",
        ":set auto_archive<CR>:set hidden_tasks=later<CR>jT",
        "id:b is on 3 lines, also on 1, line 1 \u{2014} the Later switch in [5] \
         Filters shows line 1",
    ),
    (
        "Bb id:b t:2099-01-01\nAa id:b\nCc id:b dep:z\nZz id:z\n\
         |x 2026-09-29 Aa id:b\n",
        ":set auto_archive<CR>:set hidden_tasks=later,blocked<CR>ggx",
        "id:b is on 3 lines, also on line 1, line 3 \u{2014} the Later switch \
         in [5] Filters shows line 1",
    ),
    // a move that would leave a twin names the twin by the row it is on,
    // and its hint the row moved
    (
        "Zed\nBlocker id:b\nAlpha id:b\n",
        ":set auto_archive<CR>:sort alpha<CR>ggjx",
        "id:b is on 2 lines, also on 1 — :id 2 gives one a new id",
    ),
    (
        "Blocker id:b\nA\nBlocker id:b\n",
        ":set auto_archive<CR>:do 1<CR>",
        "id:b is on 2 lines, also on 3 \u{2014} <Esc>, then :id 1 gives one a new id",
    ),
    // an id lsty may not write: its twins are named as any twin's
    (
        "Blocker id:old/key\nA\nBlocker id:old/key\n",
        ":set auto_archive<CR>:do 1<CR>",
        "id:old/key is on 2 lines, also on 3 \u{2014} <Esc>, then :id 1 gives one a new id",
    ),
    (
        "Blocker id:old/key\nA\nBlocker id:old/key\n",
        ":set auto_archive<CR>x:id 1<CR>x",
        "1 done: Blocker; archived to done.txt; hides at the next key or in \
         2 seconds",
    ),
    (
        "Zed\nBlocker id:b\nAlpha id:b\n",
        ":set auto_archive<CR>:sort alpha<CR>ggjx:id 2<CR>x",
        "2 done: Blocker; archived to done.txt as 3; \
         hides at the next key or in 2 seconds",
    ),
    // a dep on a done copy would name its todo lines: the step gives the
    // copy a new id, not a todo twin
    (
        "A id:d\nB id:d\nC|x 2026-09-28 D id:d\n",
        ":dep 3 on 4<CR>",
        "id:d is on 3 lines, also on 1, 2 — <Esc>, then :id 4 gives one a new id",
    ),
    (
        "A id:d\nB id:d\nC|x 2026-09-28 D id:d\n",
        ":dep 3 on 4<CR><Esc>:id 4<CR>:dep 3 on 4<CR>",
        "3 now waits for 4",
    ),
    // over the copy of an interrupted move, the step gives the other twin
    // a new id, and the retry finishes the move
    (
        "A\nB id:k\n|x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n",
        ":restore done:2<CR>",
        "id:k is on 2 lines, also on 3 \u{2014} <Esc>, then :id 3 gives one a new id",
    ),
    (
        "A\nB id:k\n|x 2026-09-28 B id:k\nx 2026-09-27 B id:k\n",
        ":restore done:2<CR><Esc>:id 3<CR>:restore done:2<CR>",
        "finished an interrupted move of 2",
    ),
    // nor on an id lsty may not write
    (
        "C id:old/key\nW\n",
        ":dep 2 on 1<CR>",
        "id old/key is not a valid id \u{2014} <Esc>, then :id 1 gives it a new id",
    ),
    (
        "C id:old/key\nW\n",
        ":dep 2 on 1<CR><Esc>:id 1<CR>:dep 2 on 1<CR>",
        "2 now waits for 1",
    ),
    // `go` gives no draft that its save refuses: not by an id that finds
    // another line; one that two lines share, or that is not an id, the
    // save puts a new one in place of
    (
        "Open id:o|x 2026-09-01 Old id:o\n",
        "jgo",
        "id:o is on 2 lines, also on 1 \u{2014} :id 2 gives one a new id",
    ),
    (
        "Open|x 2026-09-01 Old id:old/key\n",
        "jgo",
        "Old is archived and its id finds no single task \u{2014} x reopens \
         it first",
    ),
    (
        "A id:t\nB id:t\n",
        "jgoN<CR>",
        "2 is now id:t001 (was id:t); 3 added as id:t002: N",
    ),
    (
        "C id:old/key\n",
        "goN<CR>",
        "1 is now id:t001 (was id:old/key); 2 added as id:t002: N",
    ),
    // a done task that waits for it follows it to the new id, as with :id
    (
        "Call id:t\nCalm id:t|x 2026-09-01 W dep:t\n",
        "goN<CR>",
        "1 is now id:t001 (was id:t); 4 now links to id:t001; 2 added as \
         id:t003: N",
    ),
    (
        "Call id:t\nCalm id:t\nF|x 2026-09-01 W dep:t\n",
        "jja dep:Call<Tab><CR>",
        "3 F dep:t001; 1 is now id:t001 (was id:t); 4 now links to id:t001",
    ),
    // its `dep:` that followed to the id the save also wrote goes
    (
        "Call id:t\nCalm id:t\nF dep:t\n",
        "jja dep:Call<Tab><CR>",
        "3 F dep:t001; 1 is now id:t001 (was id:t); 3 now waits for id:t001",
    ),
    // a line no row shows, in a message about its id, is named by its
    // line, not by that id
    (
        "Alpha id:b\nBlocker id:b\nOther\n",
        ":set auto_archive<CR>/Alpha<CR>x",
        "id:b is on 2 lines, also on line 2 — :id 1 gives one a new id",
    ),
    (
        "Buy\nCall id:c1\n",
        "/Buy<CR>OX id:c1<CR>",
        "id:c1 is taken by line 2",
    ),
    (
        "Cat id:old/key\nW\n",
        "/W<CR>a dep:Cat<Tab><CR>",
        "1 W dep:t001; line 1 is now id:t001 (was id:old/key)",
    ),
    ("Buy\nCall id:c1\n", "OX id:c1<CR>", "id:c1 is taken by 3"),
    (
        "Cat id:old/key\nW\n",
        "ja dep:Cat<Tab><CR>",
        "2 W dep:t001; 1 is now id:t001 (was id:old/key)",
    ),
    // the id a pick from the popup gives such a line; an undo and a redo
    // of it show the line again
    (
        "Cat\nW\n",
        "/W<CR>a dep:Cat<Tab><CR>",
        "1 W dep:t001; line 1 is id:t001",
    ),
    (
        "Cat\nW\n",
        "/W<CR>a dep:Cat<Tab><CR>u",
        "undid: 2 W dep:t001; 1 is id:t001; hides at the next key or in 2 \
         seconds",
    ),
    (
        "Cat\nW\n",
        "/W<CR>a dep:Cat<Tab><CR>u<C-r>",
        "redid: 2 W dep:t001; 1 is id:t001; hides at the next key or in 2 \
         seconds",
    ),
    (
        "A id:a\nB\n",
        "/B<CR>:tag id:a id:z<CR>",
        "line 1 already has id:a \u{2014} a task has one id",
    ),
    // a bulk archive leaves a twin; one that names only the twin refuses
    (
        "x 2026-12-01 B id:k\nB id:k\nx 2026-12-01 C\n",
        ":archive<CR>",
        "archived 1 task to done.txt; id:k is on 2 lines; left in todo.txt; \
         hides at the next key or in 2 seconds",
    ),
    (
        "x 2026-12-01 B id:k\nB id:k\nx 2026-12-01 C\n",
        "Vjj:archive<CR>",
        "archived 1 task to done.txt; id:k is on 2 lines; left in todo.txt; \
         1 task not done; hides at the next key or in 2 seconds",
    ),
    (
        "x 2026-12-01 B id:k\nB id:k\nx 2026-12-01 C\n",
        "V:archive<CR>",
        "id:k is on 2 lines, also on 2 \
         — <Esc>, then :id 1 gives one a new id",
    ),
    (
        "C id:old/key\nW\n",
        "jV:dep on 1<CR>",
        "id old/key is not a valid id \
         — <Esc>, then :id 1 gives it a new id",
    ),
    (
        "C id:old/key\nW\n",
        "jV:dep on 1<CR><Esc>:id 1<CR>",
        "1 is now id:h8wz (was id:old/key)",
    ),
    (
        "B\nA id:a\nC id:a\n",
        ":set auto_archive<CR>jV:do<CR>",
        "id:a is on 2 lines, also on 3 \
         — <Esc>, then :id 2 gives one a new id",
    ),
    (
        "A id:a dep:w\nB id:w dep:a\nC id:a\n",
        "jVgdtoday<CR>",
        "2 → 1 → 2 is a dependency cycle \
         — <Esc><Esc>, then :id 1 gives one a new id",
    ),
    (
        "A id:a dep:w\nB id:w dep:a\nC id:a\n",
        "jV<Esc>zi<C-w>2gvt<Esc><Esc>:id 1<CR>",
        "1 is now id:bzzn (was id:a); 2 now waits for id:bzzn",
    ),
    (
        "B\nA id:a\nC id:a\n",
        ":set auto_archive<CR>jVx<Esc>:id 2<CR>",
        "2 is now id:bzzn (was id:a)",
    ),
    // a `do` hinted for a text edit that would leave its twin
    (
        "A id:a\nC id:a\n",
        ":prepend 1 'x '<CR>",
        "1: a text edit can't change a stamp — use <Esc>, then :do 1",
    ),
    (
        "A id:a\nC id:a\n",
        ":set auto_archive<CR>:prepend 1 'x '<CR>",
        "1: a text edit can't change a stamp \
         — <Esc>, then :id 1 gives one a new id",
    ),
    ("A\nB\n", "Vjgt+x<CR>", "2 tasks changed"),
    (
        "A\nB\n",
        "Vj:append pri:B<CR>",
        "1: a priority isn't set by tag \u{2014} use <Esc>gv, then :pri B",
    ),
    // a line typed without the range does not run over the selection
    (
        "A\nB\nC\n",
        "Vj:<C-u>append 3 pri:B<CR>",
        "3: a priority isn't set by tag \u{2014} use <Esc>, then :pri 3 B",
    ),
    // and the next key over the selection does
    (
        "A\nB\nC\n",
        ":append 3 pri:B<CR><Esc>Vjgtpri:B<CR>",
        "1: a priority isn't set by tag \u{2014} use <Esc>, then :pri B",
    ),
    // so too when the first of it has the tag
    (
        "A pri:B\nB\nC\n",
        "Vjgtpri:B<CR>",
        "2: a priority isn't set by tag \u{2014} use <Esc>, then :pri B",
    ),
    // each place a hint is put up in: the keys that lead from it to where
    // its command runs as it is printed
    (
        LOOPED,
        "t",
        "task 1 is blocked by 2 (B) (dependency cycle) \
         \u{2014} use :undep 1 on 2 first",
    ),
    (
        LOOPED,
        "Vjt",
        "task 1 is blocked by 2 (B) (dependency cycle) \
         \u{2014} use <Esc>, then :undep 1 on 2 first",
    ),
    (
        LOOPED,
        "Vj<Esc>zi<C-w>2gvt",
        "task 1 is blocked by 2 (B) (dependency cycle) \
         \u{2014} use <Esc><Esc>, then :undep 1 on 2 first",
    ),
    (
        LOOPED,
        "zi<C-w>2t",
        "task 1 is blocked by 2 (B) (dependency cycle) \
         \u{2014} use :undep 1 on 2 first",
    ),
    (
        LOOPED,
        ":start 1<CR>",
        "task 1 is blocked by 2 (B) (dependency cycle) \
         \u{2014} use <Esc>, then :undep 1 on 2 first",
    ),
    (
        LOOPED,
        "Vj:start<CR>",
        "task 1 is blocked by 2 (B) (dependency cycle) \
         \u{2014} use <Esc>, then :undep 1 on 2 first",
    ),
    (
        LOOPED,
        "Vjgdtoday<CR>",
        "1 \u{2192} 2 \u{2192} 1 is a dependency cycle \
         \u{2014} use <Esc><Esc>, then :undep 1 on 2 first",
    ),
    (
        "A id:z dep:b\nB id:b\n",
        "Vx",
        "task 1 is blocked by 2 (B) \u{2014} finish what it waits for \
         first, or use :do --ignore-blocked",
    ),
    (
        "A id:z dep:b\nB id:b\n",
        "V<Esc>zi<C-w>2gvx",
        "task 1 is blocked by 2 (B) \u{2014} finish what it waits for \
         first, or use :do --ignore-blocked",
    ),
    (
        "A id:z dep:b\nB id:b\n",
        ":do 1<CR>",
        "task 1 is blocked by 2 (B) \u{2014} finish what it waits for \
         first, or use <Esc>, then :do 1 --ignore-blocked",
    ),
    (
        "A id:a\nC id:a\n",
        "Ix <CR>",
        "1: a text edit can't change a stamp \u{2014} use <C-g>, then :do 1",
    ),
    (
        "A id:a\nC id:a\n",
        ":set auto_archive<CR>Ix <CR>",
        "1: a text edit can't change a stamp \
         \u{2014} <C-g>, then :id 1 gives one a new id",
    ),
    // the field of a new task is a row of its own until its keys close it
    (
        "A id:k\nC\nB id:k\n",
        "ggOZ dep:k<CR>",
        "id:k is on 2 lines \u{2014} <C-g>, then :id 1 gives one a new id",
    ),
    (
        "A id:k\nC\nB id:k\n",
        "ggoZ dep:k<CR>",
        "id:k is on 2 lines \u{2014} <C-g>, then :id 1 gives one a new id",
    ),
    (
        "A id:a dep:w\nB id:w dep:a\nC id:c\n",
        "gggOZ<CR>",
        "2 \u{2192} 3 \u{2192} 2 is a dependency cycle \
         \u{2014} use <C-g>, then :undep 1 on 2 first",
    ),
    (
        "A id:a dep:w\nB id:w dep:a\nC id:c\n",
        "jgOZ<CR>",
        "3 \u{2192} 1 \u{2192} 3 is a dependency cycle \
         \u{2014} use <C-g>, then :undep 2 on 1 first",
    ),
    (
        "A\nB\n",
        "gtpri:B<CR>",
        "1: a priority isn't set by tag \u{2014} use <Esc>, then :pri 1 B",
    ),
    // no command to type, so no keys
    (
        "A\n",
        ":pri 1<CR>",
        "missing argument \u{2014} usage: :pri REFS PRIORITY [REFS PRIORITY…]",
    ),
    // passed over: the selection stays when nothing was written, else ends
    (
        PASSED_OVER,
        "Vgd2030-01-01<CR>",
        "1 is already won't do; use <Esc>, then :reopen 1 first",
    ),
    (
        PASSED_OVER,
        "V:do<CR>",
        "1 is already won't do; use :reopen 1 first",
    ),
    (
        PASSED_OVER,
        ":do 1<CR>",
        "1 is already won't do; use :reopen 1 first",
    ),
    (
        "A\nB\n",
        "gt+x<CR>Vjgt+x<CR>",
        "1 task changed; 1 task unchanged",
    ),
    // A command over a range counts the same way: the tasks of the outcome
    // are the selected ones, changed or not; typed ones are refused.
    (
        HALF_DONE,
        "Vj:do<CR>",
        "1 task changed; 1 task already done",
    ),
    (
        "A\nx 2026-09-29 B wontdo:true\n",
        "Vj:wontdo<CR>",
        "1 task changed; 1 task already won't do",
    ),
    (
        ALL_DONE,
        "Vj:do<CR>",
        "1 is already done; 2 is already done",
    ),
    (
        FIVE,
        "Vj:do 3<CR>",
        "the selected tasks are the only tasks \u{2014} leave out the task numbers or ids",
    ),
    // An unmarked line of the done file is passed over, not completed, as
    // archived whatever its tags; a marked one keeps its own words.
    ("A\n|B\n", "Vjx", "1 task changed; 1 task already archived"),
    (
        "A\n|B\n",
        "Vj:do<CR>",
        "1 task changed; 1 task already archived",
    ),
    (
        "A\n|B\n",
        "Vj:wontdo<CR>",
        "1 task changed; 1 task already archived",
    ),
    (
        "A\n|B wontdo:true\n",
        "2T",
        "1 task won't do; 1 task already archived",
    ),
    (
        "A\n|x 2026-09-29 B\nC\n",
        "3x",
        "1 task done; 1 task already done; 1 task already archived",
    ),
    (
        "Z\n|B\n",
        "jV:do<CR>",
        "2 is already archived; use :reopen 2 first",
    ),
    // a done row beside an unmarked line of the done file is refused as `x`
    // is; marked rows of both files keep their own words
    (
        "x 2026-09-29 A\n|B\n",
        "Vj:do<CR>",
        "some are archived \u{2014} nothing changed",
    ),
    (
        "x pri:A\n|B\n",
        "Vj:done<CR>",
        "some are archived \u{2014} nothing changed",
    ),
    (
        "x 2026-09-29 A\n|x 2026-09-01 B\n",
        "Vj:do<CR>",
        "1 is already done; 2 is already done",
    ),
    // Every task passed over: the line says what its key says (the refusal
    // rows are in `a_refused_key_says_what_it_always_said`).
    (
        ALL_DONE,
        "Vj:Wontdo<CR>",
        "all are done \u{2014} <Esc>gv, then x reopens them",
    ),
    // A task passed over has no claim note, in the press or the history.
    (DUE_CLAIMED, "2gD", "1 task due today; 1 task already due"),
    (DUE_CLAIMED, "2gDu<C-r>", "redid: 2 due 2026-09-29"),
    // A move is counted as moved, and only the tasks that moved.
    (FIVE, "Vj:down<CR>", "2 tasks moved"),
    (FIVE, "jVj:reorder --after 5<CR>", "2 tasks moved"),
    // A gap in the list: one moves, the other is where it was.
    (
        "A\n\nB\nC\n",
        "Vj:reorder 1<CR>",
        "1 task moved; 1 task unchanged",
    ),
    // The next copy of a repeat shifts a line; that task is not changed.
    (
        "A due:2026-10-01 rec:1d\nx 2026-09-29 B\nC\n",
        "Vj:do<CR>",
        "1 task changed; 1 task already done",
    ),
    // Back from the done file is a change.
    // The note of the screen stays after the count.
    (
        "A|x 2026-09-01 P\nx 2026-09-01 Q\n",
        "/is:archived<CR>Vj:restore<CR>",
        HIDDEN,
    ),
    ("A|P\nQ\n", "/is:archived<CR>Vj:restore<CR>", HIDDEN),
    // What a count cannot say stays after it; a claim the write left is
    // not said.
    (CLAIMED, "Vj:append z<CR>", "2 tasks changed"),
    (
        CLAIMED,
        "Vj:do<CR>",
        "2 tasks changed; 2 was claimed by agent1",
    ),
    (
        "x 2026-09-01 P id:k\n|x 2026-09-01 P id:k\nx 2026-09-01 Q\n",
        "/is:archived<CR>Vj:restore<CR>",
        "2 tasks changed; finished an interrupted move of 1; hides at the next key or in 2 seconds",
    ),
    (
        CLAIMED,
        "Vj:start<CR>",
        "2 tasks changed; 2 was claimed by agent1; now yours",
    ),
    (
        "A\nB started:2026-09-29T0800Z\nC started:2026-09-29T0700Z owner:agent1\n",
        "3t",
        "1 started; 3 was claimed by agent1; now yours; 1 task already underway",
    ),
    (
        "A dep:c\nB\nC id:c\n",
        "Vj:do --ignore-blocked<CR>",
        "2 tasks changed",
    ),
    (
        "A due:2026-09-30\nB\n",
        "Vj:append due:2026-10-01<CR>",
        "1 already has due:2026-09-30; the first one counts; 2 tasks changed",
    ),
    (
        "A id:a\nB id:a\n",
        "Vjgt+x<CR>",
        "2 tasks changed; id:a is on 2 lines of todo.txt",
    ),
    (
        "A rec:zz\nB\n",
        "Vj:do<CR>",
        "2 tasks changed; 1 has a bad rec: value; no next occurrence",
    ),
    (
        "A rec:1d due:2026-10-01\nB\n",
        "Vj:wontdo<CR>",
        "2 tasks changed; 1 has rec:; the series ended",
    ),
    (
        "A id:k\nB\nC dep:k\n",
        "Vj:del<CR>",
        "2 tasks changed; unblocked 1",
    ),
    (
        FIVE,
        "jjVjj:down<CR>",
        "3 is already at the end; 4 is already at the end; 5 is already at the end",
    ),
    // A key over a selection says what the command says.
    (HALF_DONE, "Vjx", "1 task changed; 1 task already done"),
    (
        "A\nB started:2026-09-29T0800Z\nC\n",
        "Vjt",
        "1 task changed; 1 task already underway",
    ),
    // What a key passes over comes before the notice of the screen.
    (
        "A\nx 2026-09-29 B +k\nC\n",
        "/+k|is:open<CR>Vjx",
        "1 task changed; 1 task already done; hides at the next key or in 2 seconds",
    ),
    (
        "A\nx 2026-09-29 B +k\nC\n",
        "/+k|is:open<CR>2x",
        "1 task done; 1 task already done; hides at the next key or in 2 seconds",
    ),
    // An undo and a redo say each task of a count or a `.`, as the press did.
    ("A\nB\nC\n", "2xu", "undid: 1 done: A; 2 done: B"),
    ("A\nB\nC\n", "2xu<C-r>", "redid: 1 done: A; 2 done: B"),
    ("A\nB\nC\nD\n", "xj2.u", "undid: 3 done: C; 4 done: D"),
    (
        "A\nB\nA\n",
        "3ddu<C-r>",
        "redid: 1 deleted; 2 deleted; 3 deleted",
    ),
    ("A\nB\nC\n", "2tu", "undid: 1 started; 2 started"),
    (
        "A\nB\nC\n",
        "2Tu<C-r>",
        "redid: 1 won't do: A; 2 won't do: B",
    ),
    (
        "A\nB\nC\n",
        "2gDu",
        "undid: 1 due 2026-09-29; 2 due 2026-09-29",
    ),
    (
        "(B) A\nB\nC\n",
        "2<C-a>u<C-r>",
        "redid: 1 re-prioritized from (B) to (A); 2 prioritized (D)",
    ),
    // A task a command or a count passed over is not in the step.
    (
        "A\nB\n|x 2026-09-01 Z\n",
        ":do done:1,1<CR>u",
        "undid: 1 done: A",
    ),
    (
        "A\nB\n|x 2026-09-01 Z\n",
        ":do done:1,1<CR>u<C-r>",
        "redid: 1 done: A",
    ),
    (
        "x 2026-09-01 A\nB\n",
        ":archive 1,2<CR>u",
        "undid: archived 1 task to done.txt",
    ),
    (
        "x 2026-09-01 A\nB\n",
        ":archive 1,2<CR>u<C-r>",
        "redid: archived 1 task to done.txt; hides at the next key or in 2 \
         seconds",
    ),
    (
        "x 2026-09-01 A\nB\n|x 2026-09-01 Z\n",
        ":archive 1,3<CR>u",
        "undid: archived 1 task to done.txt",
    ),
    (
        "A\nA\nB\n",
        ":deduplicate<CR>u",
        "undid: removed 1 duplicate task",
    ),
    ("A\nB\nC\n", "jVj:up<CR>u", "undid: 2 tasks moved"),
    (
        "A\nx 2026-09-29 B\nC\n",
        "3xu",
        "undid: 1 done: A; 3 done: C",
    ),
    // An undo leaves out where a task went; a redo says it, for each.
    (
        "A\nB\nC\n",
        ":set auto_archive<CR>2xu",
        "undid: 1 done: A; 2 done: B",
    ),
    (
        "A\nB\nC\n",
        ":set auto_archive<CR>2xu<C-r>",
        "redid: 1 done: A; archived to done.txt; 2 done: B; archived to done.txt; hides at the next key or in 2 seconds",
    ),
    // A redo says the claim of each task it said.
    (
        CLAIMED,
        "jxu<C-r>",
        "redid: 2 done: B; 2 was claimed by agent1",
    ),
    (
        "A\nB rec:1w due:2026-09-29 started:2026-09-29T0800Z owner:agent1\n",
        "jxu<C-r>",
        "redid: 2 done: B; 2 was claimed by agent1",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\n",
        "2tu<C-r>",
        "redid: 1 started; 2 was claimed by agent2; now yours",
    ),
    (
        "G started:2026-09-29T0700Z owner:agent2\nA\n",
        "2tu<C-r>",
        "redid: 1 was claimed by agent2; now yours; 2 started",
    ),
    // An undo says a claim only as the lines hold it after, a reopen's too.
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\n",
        "2tu",
        "undid: 1 started; 2 is claimed by agent2",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\n",
        ":start 2<CR>",
        "2 was claimed by agent2; now yours",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\n",
        ":start 2<CR>u",
        "undid: 2 is claimed by agent2",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\n",
        ":start 2<CR>u<C-r>",
        "redid: 2 was claimed by agent2; now yours",
    ),
    (
        "A\nx 2026-09-28 B started:2026-09-29T0800Z owner:agent2\n",
        "jx",
        "2 reopened; back to agent2",
    ),
    (
        "A\nx 2026-09-28 B started:2026-09-29T0800Z owner:agent2\n",
        "jxu",
        "undid: 2 reopened",
    ),
    // A move between the files is undone and redone in the words it had.
    (
        "A\nx 2026-09-28 B\n",
        ":archive<CR>",
        "archived 1 task to done.txt; hides at the next key or in 2 seconds",
    ),
    (
        "A\nx 2026-09-28 B\n",
        ":archive<CR>u",
        "undid: archived 1 task to done.txt",
    ),
    (
        "A\nx 2026-09-28 B\n",
        ":archive<CR>u<C-r>",
        "redid: archived 1 task to done.txt; hides at the next key or in 2 seconds",
    ),
    (
        "A\nx 2026-09-28 B started:2026-09-29T0800Z owner:agent2\n",
        "jxu<C-r>",
        "redid: 2 reopened; back to agent2",
    ),
    // A reopen that stops its task says no claim but the stop's.
    (
        "A id:a\nx 2026-09-28 B dep:a started:2026-09-29T0800Z owner:agent2\n",
        "jxu<C-r>",
        "redid: 2 reopened; 2 stopped: waits for 1 (was claimed by agent2)",
    ),
    (
        "A id:a\nx 2026-09-28 B dep:a started:2026-09-29T0800Z owner:agent2\n",
        "jxu<C-r>u",
        "undid: 2 reopened",
    ),
    // A paste stops a line the file held unclaimed: it names no holder.
    (
        "A id:a\nB dep:a started:2026-09-29T0800Z owner:agent2\nC\n",
        "jddpu<C-r>",
        "redid: moved 1 task; 3 stopped: waits for 1",
    ),
    // A redo of a delete or a count says the claim by the row the task is
    // on now; an undo of them, and a move either way, says none.
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "jJu",
        "undid: 2 moved back from 3",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "jJu<C-r>",
        "redid: 2 moved to 3",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "jKu<C-r>",
        "redid: 2 moved to 1",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "jddu",
        "undid: 2 deleted",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "jddu<C-r>",
        "redid: 2 deleted; 2 was claimed by agent2",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "j2ddu<C-r>",
        "redid: 2 deleted; 2 was claimed by agent2; 3 deleted",
    ),
    (
        "A\nG started:2026-09-29T0700Z owner:agent2\nC\n",
        "jVjxu<C-r>",
        "redid: 2 tasks changed; 2 was claimed by agent2",
    ),
    // `.` repeats a block as it did, a message for each.
    (FIVE, "Vjxj.", "4 done: D; 5 done: E"),
    (CLAIMED, "Vjx", "2 tasks changed; 2 was claimed by agent1"),
    (
        "A rec:zz\nB\n",
        "Vjx",
        "2 tasks changed; 1 has a bad rec: value; no next occurrence",
    ),
    // an archived task is named by the line it was moved to
    (
        "A rec:zz\nB\n|x 2026-09-01 Old\n",
        ":set auto_archive<CR>x",
        "1 done: A; archived to done.txt as 3; 3 has a bad rec: value; no next occurrence",
    ),
    // the claim note of an archived task too
    (
        "A started:2026-09-29T0800Z owner:agent1\nB\n|x 2026-09-01 Old\n",
        ":set auto_archive<CR>x",
        "1 done: A; archived to done.txt as 3; 3 was claimed by agent1",
    ),
    (
        "A id:k\nB\nC dep:k\n",
        "Vjd",
        "2 tasks changed; unblocked 1",
    ),
    (
        "A due:2026-09-29\nB\n",
        "VjgD",
        "1 task changed; 1 task already due",
    ),
    (
        "A due:2026-09-29\nB\n",
        "Vj:due 2026-09-29<CR>",
        "1 task changed; 1 task already due",
    ),
    // Changing none, they say why, and so does `.`.
    (
        "A\nB\n",
        "Vjgt+x<CR>Vjgt+x<CR>",
        "1 already has +x; 2 already has +x",
    ),
    (
        "A\nB\n",
        "Vjgt+x<CR>.",
        "1 already has +x; 2 already has +x",
    ),
    // a task with no row is named by its line when its id finds another
    (
        "A id:b\nB id:b\nC\n",
        "ddu/zzz<CR><C-r>",
        "redid: line 1 deleted",
    ),
    // twins and their dependents come back as they were, done twins too
    (
        "T0 id:s\nT1 id:s\nW0 dep:s\nW1 dep:s\n|x 2026-09-01 D0 id:s\nx 2026-09-01 D1 id:s\n",
        "V3jdu",
        "undid: 4 tasks changed; id:s is in todo.txt and done.txt; using the todo.txt copy; id:s is on 2 lines of todo.txt; id:s is on 2 lines of done.txt",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":reopen done:1<CR>/zzz<CR>u",
        "undid: 1 reopened as line 3; id:b is in todo.txt and done.txt; using the todo.txt copy; hides at the next key or in 2 seconds",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":reopen done:1<CR>/zzz<CR>u<C-r>",
        "redid: 1 reopened as 1; id:b is on 2 lines of todo.txt; hides at the next key or in 2 seconds",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":reopen done:1<CR>/A<CR>u<C-r>",
        "redid: 2 reopened as 2; id:b is on 2 lines of todo.txt; hides at the next key or in 2 seconds",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":reopen done:1<CR>",
        "3 reopened as 3; id:b is on 2 lines of todo.txt",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":restore done:1<CR>",
        "3 reopened as 3; id:b is on 2 lines of todo.txt",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":reopen done:1<CR>u",
        "undid: 3 reopened as 3; id:b is in todo.txt and done.txt; using the todo.txt copy",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":reopen done:1<CR>u<C-r>",
        "redid: 3 reopened as 3; id:b is on 2 lines of todo.txt",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":restore done:1<CR>u",
        "undid: 3 reopened as 3; id:b is in todo.txt and done.txt; using the todo.txt copy",
    ),
    (
        "A\nB id:b\n|x 2026-09-01 D id:b\n",
        ":restore done:1<CR>u<C-r>",
        "redid: 3 reopened as 3; id:b is on 2 lines of todo.txt",
    ),
    // The stop of a task says its claim in the place of the note of it.
    (
        "A id:a\nB dep:a started:2026-09-29T0800Z owner:agent2\n\
         C dep:a started:2026-09-29T0800Z owner:agent2\n",
        "jVjgTowner:agent2<CR>",
        "2 tasks changed; 2 stopped: waits for 1 (was claimed by agent2); \
         3 stopped: waits for 1 (was claimed by agent2)",
    ),
];

/// The hints read as they are made: a renewal of a line no row shows, which
/// keys reach only past an outside edit not yet read, and a command that
/// names one among tasks that can be typed, or words. What is no command
/// keeps its line.
#[test]
fn a_hint_shows_the_step_only_for_a_task_that_cannot_be_typed() {
    let nr = |n| Nr::new(n).unwrap_or_else(|| panic!("no line {n}"));
    let named = errs::Name::on_screen;
    let said = |hint| Hint::Said(Clause::from(hint).into());
    let renew = |source| Hint::Renew {
        at: errs::At { source, nr: nr(2) },
        shared: false,
    };
    let undep = errs::Hint::Undep(
        named(Shown::Line(nr(2))),
        vec![named(Shown::Row(1))],
    );
    let run = |name| {
        let call = Call::test(Verb::Del, vec![named(name)], After::None);
        said(errs::Hint::Run(call))
    };
    let lone = ", not shown \u{2014} gc shows it";
    let rows = [
        (
            renew(errs::Source::Todo),
            ", not shown \u{2014} the Later switch in [5] Filters shows it",
        ),
        (
            renew(errs::Source::Done),
            " \u{2014} :id done:2 gives it a new id",
        ),
        (said(undep), lone),
        (run(Shown::Words("A".into())), lone),
        (run(Shown::Typed("7".into())), " \u{2014} use :del7"),
        (
            said(errs::Hint::NowOn(
                "k".into(),
                vec![named(Shown::Line(nr(2)))],
            )),
            " \u{2014} id:k is now on line 2",
        ),
    ];
    for (hint, want) in rows {
        let show = |at: Option<&errs::At>| {
            let later = at.filter(|at| at.nr == nr(2)).map(|_| Hidden::Later);
            Show::new(Before::Esc(0), false, later.into_iter().collect())
        };
        let at = (&Places::new(), Before::default(), None);
        let got = hint.tail(at, show, Clone::clone);
        let got =
            errs::render_all(&[got], crate::said::shown, &Lsty::TUI, false);
        assert_eq!(errs::lossy(&got), want);
    }
    // a line the list no longer has: `gc`
    let gone = errs::At {
        source: errs::Source::Todo,
        nr: nr(9),
    };
    let hint = Hint::Twin(gone, Vec::new());
    let (_dir, model) =
        crate::test_util::workdir_model("A\n", Config::default());
    let got = model.hint_tail(&hint, Places::new());
    let got = errs::render_all(&[got], crate::said::shown, &Lsty::TUI, false);
    assert_eq!(errs::lossy(&got), " \u{2014} gc shows line 9");
}

/// Of each row of [`COUNTED`] with a command after `<C-g>`, what the command
/// says and what the keys of the row say after it.
const STEPS: [[&str; 2]; 6] = [
    [
        "1 done: A; id:a is on 2 lines of todo.txt",
        "2: a text edit can't change a stamp \u{2014} use <C-g>, then :do 2",
    ],
    [
        "1 is now id:bzzn (was id:a)",
        "1: a text edit can't change a stamp \u{2014} use <C-g>, then :do 1",
    ],
    ["1 is now id:2gx1 (was id:k)", "1 added as id:t002: Z"],
    ["1 is now id:2gx1 (was id:k)", "2 added as id:t002: Z"],
    ["1 no longer waits for 2", "1 added as id:t002: Z"],
    ["2 no longer waits for 1", "3 added as id:t002: Z"],
];

#[test]
fn several_tasks_are_counted() {
    let mut steps = STEPS.iter();
    for &(list, typed, want) in COUNTED {
        let got = said_of(list, 41, typed);
        assert_eq!(got.as_deref(), Some(want), "{typed}");
        // the command after the keys, typed as printed, runs
        if let Some((_, call)) = want.split_once("<C-g>, then :") {
            let call = call.split(" gives ").next().unwrap_or(call);
            let call = call.trim_end_matches(" first");
            let step = format!("{typed}<C-g>:{call}<CR>");
            let says = [&step, &format!("{step}{typed}")]
                .map(|typed| said_of(list, 41, typed).unwrap_or_default());
            let want = steps.next().map(|says| says.map(str::to_owned));
            assert_eq!(Some(says), want, "{step}");
        }
    }
    assert_eq!(steps.next(), None, "a step no row has");
}

#[test]
fn one_task_keeps_its_message_however_long() {
    let name = format!("+{}", "x".repeat(60));
    let said = said(40, &format!("gt{name}<CR>"));
    assert_eq!(said, Some(format!("1 tagged {name}")));
}

/// The keys typed in the search, and its text after them.
const SEARCH_COMPLETES: [(&str, &str); 29] = [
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
    // an escaped quote does not close a quoted name, nor open a phrase
    ("/+\"a\\\"b\" @e<Tab>", "+\"a\\\"b\" @email"),
    ("/+\"a\\\"b @e<Tab>", "+\"a\\\"b @e"),
    ("/+home|+w<Tab>", "+home|+work"),
    ("/is:done|is:la<Tab>", "is:done|is:later"),
    ("/+h|+w<Left><Left><Left><Tab>", "+home|+w"),
    ("/+ho|+w<Left><Left><Left><Left><Tab>", "+home|+w"),
];

fn shown(model: &Model) -> bool {
    model.line.as_ref().is_some_and(|l| l.comp.is_some())
}

fn cursor_of(model: &Model) -> Option<usize> {
    model.line.as_ref().map(|l| l.field.chars(l.field.cursor()))
}

/// After `typed`, which ends in `<Tab>`s: with candidates shown `<C-y>`
/// keeps the line as it stands and closes them, `<C-e>` closes them and
/// puts back the text and the cursor from before the `<Tab>`; with none
/// the keys are the line's own, `<C-e>` goes to the line end.
fn strip_keys_act(dir: &Path, typed: &str, want: &str) {
    let before = typed.split("<Tab>").next().unwrap();
    let mut plain = model_of(dir);
    keys(&mut plain, before);
    let mut tabbed = model_of(dir);
    keys(&mut tabbed, typed);
    let strip = shown(&tabbed);
    let mut kept = model_of(dir);
    keys(&mut kept, &format!("{typed}<C-y>"));
    assert_eq!(text_of(&kept), want, "{typed} <C-y>");
    assert_eq!(cursor_of(&kept), cursor_of(&tabbed), "{typed} <C-y>");
    assert!(!shown(&kept), "{typed} <C-y>");
    let mut closed = model_of(dir);
    keys(&mut closed, &format!("{typed}<C-e>"));
    assert!(!shown(&closed), "{typed} <C-e>");
    if strip {
        assert_eq!(text_of(&closed), text_of(&plain), "{typed} <C-e>");
        assert_eq!(cursor_of(&closed), cursor_of(&plain), "{typed} <C-e>");
        assert_eq!(closed.rows.len(), plain.rows.len(), "{typed} <C-e>");
    } else {
        assert_eq!(cursor_of(&closed), Some(text_of(&closed).chars().count()));
    }
}

/// One row per kind of word the strip completes, and one with no strip.
#[test]
fn the_strip_keys_act_on_each_kind_of_word() {
    let dir = workdir(LIST);
    for (typed, want) in [
        ("/+w<Tab>", "+work"),
        ("/+a<Tab>", "+\"a|b\""),
        ("/+a|file:to<Tab>", "+a|file:todo.txt"),
        ("/dep:<Tab>", "dep:a1"),
        ("gt+w<Tab>", "+work"),
        (":ls +w<Tab>", "ls +work"),
        ("V:ls +w<Tab>", "'<,'>ls +work"),
        ("/+w|+a<Left><Left><Left><Tab>", "+work|+a"),
        ("/+wo<Left><Tab>", "+work"),
        (":ls ope<Left><Tab>", "ls ope"),
        ("GgTa <Tab><Tab><Tab><Tab><S-Tab><S-Tab>", "a @k"),
    ] {
        strip_keys_act(dir.path(), typed, want);
    }
}

#[test]
fn the_search_completes_the_alternative_under_the_cursor() {
    let dir = workdir(LIST);
    for (typed, want) in SEARCH_COMPLETES {
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(text_of(&model), want, "{typed}");
    }
    // A value that is not UTF-8 is not offered, as it would find nothing.
    let odd = workdir(b"A note:caf\xe9 keynote:a\nB note:x\xe2\x80\xa8y\n");
    let mut model = model_of(odd.path());
    keys(&mut model, "/note:<Tab>");
    assert_eq!(text_of(&model), "note:x\u{2028}y");
    // Nor another key's value.
    keys(&mut model, "<Tab>");
    assert_eq!(text_of(&model), "note:");
    // Round to the word as typed, the cursor is where it was left.
    let mut model = model_of(dir.path());
    keys(&mut model, "/+wo<Left><Tab><Tab><Tab>");
    assert_eq!(text_of(&model), "+wo");
    assert_eq!(cursor_of(&model), Some(2));
}

/// The keys typed on the `:` line, and its text after them.
const COMMAND_COMPLETES: [(&str, &str); 30] = [
    (":ls file:to<Tab>", "ls file:todo.txt"),
    (":ls --filter=-file:to<Tab>", "ls --filter=-file:todo.txt"),
    (":ls --filter=\u{301}+h<Tab>", "ls --filter=\u{301}+home"),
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
    (":ls ope<Left><Tab>", "ls ope"),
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

/// Only the user's own keys of the line beat the candidates' `<C-e>`,
/// whole or as the start of a longer key, with no warning; `<C-y>` keeps
/// the candidate as it always did. The first key of a longer binding waits:
/// a paste types it first, as a key matching nothing would; a wheel, a
/// release or a resize leave it waiting.
#[test]
fn the_users_keys_of_the_line_win_over_the_candidates_keys() {
    let own = |action: &str, key: &str| {
        format!("[command]\n{action} = [\"{key}\"]\n")
    };
    let waits = own("cursor_left", "jk");
    let plain =
        |(toml, pressed, want): (String, &'static str, &'static str)| {
            (toml, pressed, None, "", want)
        };
    let mut cases = [
        (String::new(), "<C-e>", "ls +h"),
        (String::new(), "<C-y>", "ls +home"),
        (own("line_end", "<C-e>"), "<C-e>", "ls +home"),
        (own("delete_to_start", "<C-e>"), "<C-e>", ""),
        (own("cursor_left", "<C-e>x"), "<C-e>x", "ls +home"),
        (own("line_end", "<c-e>"), "<C-e>", "ls +home"),
        (
            "[insert]\nline_end = [\"<C-e>\"]\n".into(),
            "<C-e>",
            "ls +h",
        ),
        (
            "[completion]\nclose = [\"<Esc>\"]\n".into(),
            "<C-e>",
            "ls +h",
        ),
    ]
    .map(plain)
    .to_vec();
    let paste: Between = Some(|| Msg::Paste("y".to_owned()));
    let wheel: Between = Some(|| gesture(Gesture::Wheel { up: true }));
    let release: Between = Some(|| gesture(Gesture::Up));
    let resize: Between = Some(|| Msg::Resize(100, 30));
    cases.extend([
        (waits.clone(), "j", paste, "k", "ls +homejyk"),
        (waits.clone(), "j", wheel, "kZ", "ls +homZe"),
        (waits.clone(), "j", release, "kZ", "ls +homZe"),
        (waits, "j", resize, "kZ", "ls +homZe"),
    ]);
    for (toml, pressed, between, after, want) in cases {
        let dir = workdir(LIST);
        fs::write(dir.path().join("keys.toml"), &toml).unwrap();
        let mut model = model_of(dir.path());
        keys(&mut model, &format!(":ls +h<Tab>{pressed}"));
        if let Some(msg) = between {
            model.update(msg());
        }
        keys(&mut model, after);
        assert_eq!(text_of(&model), want, "{toml} {pressed}");
        assert!(model.message.text().is_none(), "{toml} {pressed}");
    }
}

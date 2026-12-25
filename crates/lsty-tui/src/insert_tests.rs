use std::{
    fs,
    time::{Duration, SystemTime},
};

use lsty_core::{
    config::{Config, Filter, LineNumbers},
    ops::LIST_CHANGED,
};

use crate::{
    field::Field,
    messages::Tone,
    model::Model,
    msg::Msg,
    test_util::{
        alone, deps, held_lock, keys, model_of, press, reload, screen,
        settled, started, todo_of, workdir, workdir_model,
    },
};

const LIST: &str = "Buy\nCall\n";

fn keeping() -> Config {
    Config {
        keep_adding: true,
        ..alone()
    }
}

fn mode_of(model: &Model) -> String {
    let rows = screen(model, 80, 24);
    rows.last().cloned().unwrap_or_default()
}

// Nothing is written when nothing changed; a stray blank is no
// mistake either.
#[test]
fn a_draft_that_was_not_changed_writes_nothing() {
    for key in ["<CR>", "<Esc>", "<Space><CR>"] {
        let dir = workdir(LIST);
        let path = dir.path().join("todo.txt");
        let old = SystemTime::UNIX_EPOCH + Duration::from_hours(438_288);
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        let mut model = model_of(dir.path());
        press(&mut model, "a");
        assert!(model.cursor_at().is_some());
        keys(&mut model, key);
        assert!(model.cursor_at().is_none(), "{key}: still in INSERT");
        let seen = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(seen, old, "{key}");
        assert_eq!(todo_of(dir.path()), LIST);
        assert_eq!(model.message.tone, Tone::Notice, "{key}");
    }
}

/// A list, the keys of one edit and the list after.
type Kept = (&'static [u8], &'static str, &'static [u8]);

/// A list, the keys, the list another program leaves, the list after and
/// whether `<CR>` closes the field.
type Theirs = (
    &'static [u8],
    &'static str,
    &'static str,
    &'static str,
    bool,
);

const KEPT: &[Kept] = &[
    (b"A caf\xe9\n", "a z<CR>", b"A caf\xe9 z\n"),
    (
        b"Review file:notes-\xff.txt id:aaaa\n",
        "A now<CR>",
        b"Review file:notes-\xff.txt now id:aaaa\n",
    ),
    (
        b"Call id:ab\xe2\x80\xa8cd\n",
        "IZ<CR>",
        b"ZCall id:ab\xe2\x80\xa8cd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "IZ<CR>",
        b"ZCall me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "ccZ<CR>",
        b"Z me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call dep:ab\xe2\x80\xa8cd\n",
        "IZ<CR>",
        b"ZCall dep:ab\xe2\x80\xa8cd\n",
    ),
    (
        b"Call +caf\xe9 dep:a\xffb id:a\xffb\r x\n",
        "IZ<CR>",
        b"ZCall +caf\xe9 dep:a\xffb id:a\xffb\r x\n",
    ),
    // a backspace takes one whole character of the file, also one the field
    // would read as a byte, or as its own mark
    (b"Call \xf4\x8f\xbe\xa9\n", "A<BS>z<CR>", b"Call z\n"),
    (
        b"Call \xa9\xf4\x8f\xbe\xa9\n",
        "A<BS>z<CR>",
        b"Call \xa9z\n",
    ),
    (b"Call ab\xf3\xa0\x87\xaf\n", "A<BS>z<CR>", b"Call az\n"),
    (b"Call a\xa9\xf3\xa0\x87\xaf\n", "A<BS>z<CR>", b"Call az\n"),
    // taken back, or given up: nothing is written
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "az<BS><CR>",
        b"Call me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "az<C-g>",
        b"Call me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "IZ<Esc>",
        b"ZCall me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "AZ<CR>",
        b"Call me\xe2\x80\xa8id:abcdZ\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "IZ<End>Y<CR>",
        b"ZCall me\xe2\x80\xa8id:abcdY\n",
    ),
    // the break goes only when the person takes it
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "I<Right><Right><Right><Right><Right><Right><Right><Del><CR>",
        b"Call meid:abcd\n",
    ),
    (
        b"Call me id:ab\xe2\x80\xa8cd\n",
        "AZ<CR>",
        b"Call meZ id:ab\xe2\x80\xa8cd\n",
    ),
    (
        b"Call me\xe2\x80\xa8dep:k1\n",
        "IZ<CR>",
        b"ZCall me\xe2\x80\xa8dep:k1\n",
    ),
    // a `dep:` in the word the person touched is checked, and refused
    (
        b"Call dep:k1\xe2\x80\xa8\n",
        "AZ<CR>",
        b"Call dep:k1\xe2\x80\xa8\n",
    ),
    (
        b"Call +pr\xe2\x80\xa8oj\n",
        "ccZ<CR>",
        b"Z +pr\xe2\x80\xa8oj\n",
    ),
    (
        b"Call a\xe2\x80\xa8+p b\xe2\x80\xa8@c c\xe2\x80\xa8k:v d\
          \xe2\x80\xa82026-01-01\n",
        "IZ<CR>",
        b"ZCall a\xe2\x80\xa8+p b\xe2\x80\xa8@c c\xe2\x80\xa8k:v d\
          \xe2\x80\xa82026-01-01\n",
    ),
    // undone and redone, to the byte
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "IZ<CR>u<C-r>",
        b"ZCall me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "IZ<CR>xuu",
        b"Call me\xe2\x80\xa8id:abcd\n",
    ),
    // twins: the gap before the id is the only change
    (
        b"id:k me\xe2\x80\xa8+p\nid:k\n",
        "i<CR>",
        b"id:k me\xe2\x80\xa8+p\nid:k\n",
    ),
    (
        b"id:k me\xe2\x80\xa8+p\nid:k\n",
        "IZ<CR>",
        b"Z id:k me\xe2\x80\xa8+p\nid:k\n",
    ),
    // the keys around the field leave the line as it is
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "2IZ<CR>",
        b"ZCall me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\nb\n",
        "IZ<CR>j.",
        b"ZCall me\xe2\x80\xa8id:abcd\nb\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "x",
        b"x 2026-09-29 Call me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "Vx",
        b"x 2026-09-29 Call me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\n",
        "Vjcc<Esc>",
        b"Call me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Call me\xe2\x80\xa8id:abcd\nb\n",
        "ddp",
        b"\nb\nCall me\xe2\x80\xa8id:abcd\n",
    ),
    (
        b"Buy +a\xe2\x80\xa8b\n",
        "o x<CR>",
        b"Buy +a\xe2\x80\xa8b\n",
    ),
    // a character that looks like a stood-in byte is itself
    (
        b"A \xf4\x8f\xbf\xa9\n",
        "a z<CR>",
        b"A \xf4\x8f\xbf\xa9 z\n",
    ),
    // also where the popup puts it in
    (
        b"A +a\xf4\x8f\xbf\xa9\nB\n",
        "jA +a<Tab><CR>",
        b"A +a\xf4\x8f\xbf\xa9\nB +a\xf4\x8f\xbf\xa9\n",
    ),
    (
        b"C\nA +a\xf4\x8f\xbf\xa9\n",
        "oB +a<Tab><CR>",
        b"C\n2026-09-29 B +a\xf4\x8f\xbf\xa9 id:t001\nA +a\xf4\x8f\xbf\xa9\n",
    ),
    // the word of a task's field is the file's text when it asks for names
    (
        b"A +a\xf3\xa0\x87\xafy\nB +a\xf3\xa0\x87\xafx\n",
        "A<BS><Tab><CR>",
        b"A +a\xf3\xa0\x87\xafx\nB +a\xf3\xa0\x87\xafx\n",
    ),
    (
        b"caf\xe9 +\xf4\x8f\xbe\xa9y\nB +\xf4\x8f\xbe\xa9x\n",
        "A<BS><Tab><CR>",
        b"caf\xe9 +\xf4\x8f\xbe\xa9x\nB +\xf4\x8f\xbe\xa9x\n",
    ),
    // a bad byte is no part of a real character
    (
        b"A +\xa9y\nB +\xf4\x8f\xbe\xa9x\n",
        "A<BS><Tab><CR>",
        b"A +\xa9\nB +\xf4\x8f\xbe\xa9x\n",
    ),
    // the word typed is the candidate: <CR> saves at once
    (
        b"A +\xf4\x8f\xbe\xa9y\nB +\xf4\x8f\xbe\xa9x\n",
        "A<BS>x<CR>",
        b"A +\xf4\x8f\xbe\xa9x\nB +\xf4\x8f\xbe\xa9x\n",
    ),
    // a new task's field already holds the file's text
    (
        b"C\nA +a\xf4\x8f\xbf\xa9x\n",
        "oB +a<Tab><BS><Tab><CR>",
        b"C\n2026-09-29 B +a\xf4\x8f\xbf\xa9x id:t001\nA +a\xf4\x8f\xbf\xa9x\n",
    ),
];

// A line that is not UTF-8 or has a line break in a word is written as it
// was where the field did not touch it.
#[test]
fn a_line_keeps_its_breaks_and_bad_bytes_through_the_field() {
    let raw = b"caf\xe9\n";
    let dir = workdir(raw);
    let mut model = model_of(dir.path());
    keys(&mut model, "i<CR>");
    assert_eq!(fs::read(dir.path().join("todo.txt")).unwrap(), raw);
    // nor where a gap the field opened before a twin's id is taken out
    let raw = b"id:k caf\xe9\nid:k\n";
    let dir = workdir(raw);
    let mut model = model_of(dir.path());
    keys(&mut model, "i<C-d><CR>");
    assert_eq!(fs::read(dir.path().join("todo.txt")).unwrap(), raw);
    let raw = "A x\u{2028}y\n";
    let dir = workdir(raw);
    let mut model = model_of(dir.path());
    keys(&mut model, "i<CR>");
    assert_eq!(todo_of(dir.path()), raw);
    keys(&mut model, "a z<CR>");
    assert_eq!(todo_of(dir.path()), "A x\u{2028}y z\n");
    for (raw, seq, want) in KEPT {
        let dir = workdir(raw);
        let mut model = model_of(dir.path());
        keys(&mut model, seq);
        let got = fs::read(dir.path().join("todo.txt")).unwrap();
        assert_eq!(
            got.escape_ascii().to_string(),
            want.escape_ascii().to_string(),
            "{seq}"
        );
    }
    // Another program writes while the field is open: an untouched field
    // is closed as it is, a typed one is written only to its own line.
    let moved = "New\nCall me\u{2028}id:abcd\n";
    let other: &[Theirs] = &[
        (b"Buy caf\xe9\n", "i", "Sell\n", "Sell\n", true),
        (
            b"Call me\xe2\x80\xa8id:abcd\n",
            "IZ",
            "Sell\n",
            "Sell\n",
            false,
        ),
        (
            b"Call me\xe2\x80\xa8id:abcd\n",
            "IZ",
            moved,
            "New\nZCall me\u{2028}id:abcd\n",
            true,
        ),
    ];
    for (raw, seq, theirs, want, closes) in other {
        let dir = workdir(raw);
        let mut model = model_of(dir.path());
        keys(&mut model, seq);
        fs::write(dir.path().join("todo.txt"), theirs).unwrap();
        reload(&mut model);
        keys(&mut model, "<CR>");
        assert_eq!(todo_of(dir.path()), *want, "{seq} {theirs}");
        assert_eq!(model.cursor_at().is_none(), *closes, "{seq} {theirs}");
    }
}

// In an empty list: the first task.
#[test]
fn o_creates_the_first_task_of_an_empty_list() {
    let dir = workdir("");
    fs::write(dir.path().join("todo.txt"), "").unwrap();
    let mut model = model_of(dir.path());
    keys(&mut model, "oFirst<CR>");
    assert_eq!(todo_of(dir.path()), "2026-09-29 First id:t001\n");
    assert!(model.cursor_at().is_none());
    assert_eq!(model.cursor, 0);
}

#[test]
fn keep_adding_opens_another_new_task_below_the_one_written() {
    for (seq, want) in [
        (
            "o",
            "Buy\n2026-09-29 One id:t001\n2026-09-29 Two id:t002\nCall\n",
        ),
        (
            "O",
            "2026-09-29 One id:t001\n2026-09-29 Two id:t002\nBuy\nCall\n",
        ),
    ] {
        let (dir, mut model) = workdir_model(LIST, keeping());
        keys(&mut model, &format!("{seq}One<CR>"));
        assert!(model.cursor_at().is_some(), "{seq}: a field is open");
        keys(&mut model, "Two<CR><CR>");
        assert_eq!(todo_of(dir.path()), want, "{seq}");
        assert!(model.cursor_at().is_none(), "{seq}: an empty one ends");
    }
}

#[test]
fn cancel_on_a_new_task_with_nothing_typed_keeps_no_draft() {
    let (dir, mut model) = workdir_model(LIST, keeping());
    keys(&mut model, "oOne<CR><Esc>");
    assert!(model.cursor_at().is_none());
    assert_eq!(model.message.text(), None);
    press(&mut model, "u");
    assert_eq!(todo_of(dir.path()), LIST);
}

#[test]
fn a_types_at_the_end_of_the_text_and_keep_adding_leaves_the_task_alone() {
    // `A` types at the end of the text, before the `id:` that ends it,
    // never into the head; a cluster that joins the gap stays whole.
    for (list, want) in [
        (LIST, "Buy!\nCall\n"),
        ("Buy  id:1\nCall\n", "Buy!  id:1\nCall\n"),
        ("a\u{600}  id:1\nCall\n", "a!\u{600}  id:1\nCall\n"),
        ("x 2026-01-01 id:1\nCall\n", "x 2026-01-01 ! id:1\nCall\n"),
    ] {
        let (dir, mut model) = workdir_model(list, keeping());
        keys(&mut model, "A!<CR>");
        assert_eq!(todo_of(dir.path()), want, "{list:?}");
        assert!(model.cursor_at().is_none());
    }
}

// The cursor goes to the new task wherever the order puts its row: next to
// the task it was on, above or below it in a sorted list, or, pasted, under
// a task just archived that still shows.
#[test]
fn a_new_task_takes_the_cursor_and_ends_insert_mode() {
    for (seq, want, cursor) in [
        ("oOne<CR>", "Buy\n2026-09-29 One id:t001\nCall\nPay\n", 1),
        (
            ":sort alpha<CR>GoAsk<CR>",
            "Buy\nCall\nPay\n2026-09-29 Ask id:t001\n",
            0,
        ),
        (
            ":sort alpha<CR>OZip<CR>",
            "2026-09-29 Zip id:t001\nBuy\nCall\nPay\n",
            3,
        ),
        ("yyGxp", "Buy\nCall\n\n2026-09-29 Buy id:t001\n", 3),
    ] {
        let config = Config {
            auto_archive: true,
            ..alone()
        };
        let list = format!("{LIST}Pay\n");
        let (dir, mut model) = workdir_model(&list, config);
        keys(&mut model, seq);
        assert_eq!(todo_of(dir.path()), want, "{seq}");
        assert!(model.cursor_at().is_none(), "{seq}");
        assert_eq!(model.cursor, cursor, "{seq}");
    }
}

// Nothing typed, nothing created.
#[test]
fn a_new_task_with_only_spaces_is_not_created() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "o<CR>o   <Esc>");
    assert_eq!(todo_of(dir.path()), LIST);
    assert_eq!(model.message.text(), None);
}

// The draft comes back with `u`, once.
#[test]
fn u_brings_a_discarded_draft_back_once() {
    let (dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "izzz<C-g>");
    assert_eq!(model.message.text(), Some("edit discarded — u restores"));
    press(&mut model, "u");
    assert!(model.cursor_at().is_some());
    assert!(mode_of(&model).starts_with(" I "));
    keys(&mut model, "<Esc>");
    assert_eq!(todo_of(dir.path()), "zzzBuy\nCall\n");
    press(&mut model, "u");
    assert_eq!(model.message.text(), Some("undid: 1 zzzBuy"));
    assert_eq!(todo_of(dir.path()), LIST);
}

// The task is gone when `u` brings the draft back.
#[test]
fn a_kept_draft_of_a_deleted_task_says_so() {
    let (dir, mut model) = workdir_model(LIST, alone());
    keys(&mut model, "izzz<C-g>");
    fs::write(dir.path().join("todo.txt"), "Call\n").unwrap();
    reload(&mut model);
    keys(&mut model, ":undo<CR>");
    assert_eq!(model.message.text(), Some(LIST_CHANGED));
    assert!(model.line.is_none());
    press(&mut model, "u");
    assert_eq!(model.message.text(), Some("nothing to undo"));
}

// The edit actions do not open on an archive row.
#[test]
fn an_archived_task_cannot_be_edited() {
    let dir = workdir("Open\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old\n").unwrap();
    let config = Config {
        hidden_tasks: Vec::new(),
        ..alone()
    };
    let mut model = started(deps(dir.path(), config));
    press(&mut model, "Gi");
    assert!(model.cursor_at().is_none());
    assert_eq!(model.message.text(), Some("Old is archived — x reopens it"));
}

// A paste is one event, and breaks in it are spaces; it goes into the
// open field or text line, and nowhere else.
#[test]
fn a_paste_goes_into_the_open_input_only() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    model.update(Msg::Paste("ignored".to_owned()));
    assert_eq!(todo_of(dir.path()), LIST);
    press(&mut model, "a");
    model.update(Msg::Paste(" one\ntwo".to_owned()));
    keys(&mut model, "<CR>");
    assert_eq!(todo_of(dir.path()), "Buy one two\nCall\n");
    keys(&mut model, "gt");
    model.update(Msg::Paste("+a\n+b".to_owned()));
    keys(&mut model, "<CR>");
    assert_eq!(todo_of(dir.path()), "Buy one two +a +b\nCall\n");
    // the filters of the help, of the theme chooser and of `/` take it too,
    // after a key that waits in them; a key that waits in the popup itself
    // is typed nowhere and goes on waiting
    let toml = "[command]\ncancel = [\"jk\"]\n\
                [help]\nsearch = [\"/\", \"gs\"]\n\
                [picker]\nsearch = [\"/\", \"gs\"]\n";
    fs::write(dir.path().join("keys.toml"), toml).unwrap();
    for (open, typed, after, want) in [
        ("?/", "x\r\nz", "", "x z"),
        (":theme<CR>/", "y\tz", "", "y z"),
        ("/", "Ca\tl", "", "Ca l"),
        ("?/j", "X", "z", "jXz"),
        (":theme<CR>/j", "X", "z", "jXz"),
        ("/j", "X", "z", "jXz"),
        ("?g", "X", "sz", "z"),
        (":theme<CR>g", "X", "sz", "z"),
    ] {
        let mut model = model_of(dir.path());
        keys(&mut model, open);
        model.update(Msg::Paste(typed.to_owned()));
        keys(&mut model, after);
        let text = model.line.as_ref().map(|l| l.field.text());
        let text = text
            .or_else(|| model.help_field().map(Field::text))
            .or_else(|| model.theme_field().map(Field::text));
        assert_eq!(text, Some(want), "{open}");
    }
    // a help over an open line has the keys, so the paste too
    let mut model = model_of(dir.path());
    keys(&mut model, ":ab");
    model.open_help("");
    keys(&mut model, "/");
    model.update(Msg::Paste("x".to_owned()));
    let line = model.line.as_ref().map(|l| l.field.text());
    let help = model.help_field().map(Field::text);
    assert_eq!((line, help), (Some("ab"), Some("x")));
    // and `/` narrows the list to it, as typing does
    let mut model = model_of(dir.path());
    keys(&mut model, "/");
    model.update(Msg::Paste("Cal".to_owned()));
    assert_eq!(model.rows.len(), 1);
}

// A lock timeout keeps the draft open; commit again retries.
#[test]
fn a_busy_lock_keeps_the_draft() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    model.deps.config.lock_timeout = Duration::from_millis(50);
    press(&mut model, "ax");
    let mut held = held_lock(dir.path());
    keys(&mut model, "<CR>");
    assert!(model.cursor_at().is_some());
    assert!(model.message.text().unwrap_or("").contains("is busy"));
    held.release().unwrap();
    keys(&mut model, "<CR>");
    assert_eq!(todo_of(dir.path()), "Buyx\nCall\n");
}

// With keep_adding on, a new task whose write fails does not chain: the
// draft stays with its text and no second field opens.
#[test]
fn a_failed_write_of_a_new_task_does_not_chain() {
    let (dir, mut model) = workdir_model(LIST, keeping());
    model.deps.config.lock_timeout = Duration::from_millis(50);
    keys(&mut model, "oz");
    let mut held = held_lock(dir.path());
    keys(&mut model, "<CR>");
    let text = model.edit.as_ref().map(|d| d.field.text().to_owned());
    assert_eq!(text.as_deref(), Some("z"), "the draft was not kept");
    assert!(model.message.text().unwrap_or("").contains("is busy"));
    held.release().unwrap();
    assert_eq!(todo_of(dir.path()), LIST);
}

// A word ends at a space or a tab only: a no-break space is typed text.
#[test]
fn a_new_task_differing_from_its_prefill_by_a_no_break_space_is_kept() {
    let (_dir, mut model) = workdir_model("A +home\nB\n", keeping());
    keys(&mut model, "o");
    let shown = model
        .edit
        .as_ref()
        .map_or_default(|d| d.field.text().to_owned());
    assert!(shown.contains("+home"), "{shown:?}");
    keys(&mut model, "\u{a0}<Esc>");
    assert!(model.cursor_at().is_some(), "the draft was thrown away");
}

/// What the field of a new task holds after `keys` opened it.
fn opened(config: Config, todo: impl AsRef<[u8]>, keys_: &str) -> String {
    let dir = workdir(todo);
    let mut model = started(deps(dir.path(), config));
    for part in keys_.split('|') {
        settled(&mut model, part);
    }
    model
        .edit
        .as_ref()
        .map_or_default(|d| d.field.text().to_owned())
}

#[test]
fn a_new_task_starts_with_the_projects_of_the_task_beside_it() {
    let todo = "A +x +work.acme @c\nB +y\nC\n";
    for (case, keys_, want) in [
        ("o, two projects", "o", " +x +work.acme"),
        ("O, two projects", "O", " +x +work.acme"),
        ("o, one project", "jo", " +y"),
        ("O, none", "jjO", ""),
        ("o, none", "jjo", ""),
    ] {
        assert_eq!(opened(alone(), todo, keys_), want, "{case}");
    }
    // A name is filled in byte for byte, or left out.
    let odd = b"A +caf\xe9 +a\xe2\x80\xa8b +c\xf4\x8f\xbe\xa9 +d\x07\n";
    assert_eq!(opened(alone(), odd, "o"), " +c\u{10ffa9} +d\u{7}");
}

#[test]
fn a_new_task_has_no_inherited_project_without_an_task_beside_it() {
    assert_eq!(opened(alone(), "", "o"), "");
    let dir = workdir("A\n");
    fs::write(dir.path().join("done.txt"), "x 2026-09-01 Old +gone\n")
        .unwrap();
    let config = Config {
        hidden_tasks: Vec::new(),
        ..alone()
    };
    let mut model = started(deps(dir.path(), config));
    keys(&mut model, "jo");
    let text = model.edit.as_ref().map(|d| d.field.text().to_owned());
    assert_eq!(text.as_deref(), Some(""));
}

#[test]
fn the_sidebar_a_search_and_a_filter_have_no_bearing_on_the_prefill() {
    let config = Config {
        inherit_context: true,
        show_sidebar: true,
        ..alone()
    };
    let todo = "A +x @c\nB +y\nC\n";
    for (case, keys_, want) in [
        ("a search", "/B<CR>o", " +y"),
        ("a chosen project", "<C-w>3x|<C-w>1jo", " +x @c"),
        ("a chosen context, none beside", "<C-w>4x<C-w>1/zz<CR>o", ""),
        (
            "a chosen project, an empty list",
            "<C-w>3x<C-w>1/B<CR>o",
            "",
        ),
    ] {
        assert_eq!(opened(config.clone(), todo, keys_), want, "{case}");
    }
    let named = Config {
        filters: vec![Filter {
            name: "first".to_owned(),
            query: "A".to_owned(),
        }],
        start_filter: Some("first".to_owned()),
        ..config
    };
    assert_eq!(opened(named, todo, "o"), " +x @c");
}

#[test]
fn the_option_off_leaves_no_prefill_whatever_the_sidebar_chose() {
    let config = Config {
        inherit_project: false,
        show_sidebar: true,
        ..alone()
    };
    assert_eq!(opened(config, "A +x @c\n", "<C-w>3x<C-w>1o"), "");
}

#[test]
fn a_prefilled_new_task_with_nothing_typed_writes_nothing() {
    let (dir, mut model) = workdir_model("A +x\n", alone());
    keys(&mut model, "o<CR>");
    assert!(model.edit.is_none());
    assert_eq!(todo_of(dir.path()), "A +x\n");
}

#[test]
fn the_follow_up_of_keep_adding_inherits_from_the_task_just_written() {
    let (_dir, mut model) = workdir_model("A\n", keeping());
    keys(&mut model, "oB +x<CR>");
    let text = model.edit.as_ref().map(|d| d.field.text().to_owned());
    assert_eq!(text.as_deref(), Some(" +x"));
}

#[test]
fn the_two_inherit_options_are_independent() {
    let todo = "A +x +y @c @d.e\nB\n";
    for (projects, contexts, want) in [
        (false, false, ""),
        (true, false, " +x +y"),
        (false, true, " @c @d.e"),
        (true, true, " +x +y @c @d.e"),
    ] {
        let config = Config {
            inherit_project: projects,
            inherit_context: contexts,
            ..alone()
        };
        let case = format!("projects {projects}, contexts {contexts}");
        assert_eq!(opened(config.clone(), todo, "o"), want, "{case}");
        assert_eq!(opened(config.clone(), todo, "O"), want, "{case}");
        assert_eq!(opened(config, todo, "jo"), "", "{case}: no names");
    }
}

#[test]
fn the_follow_up_of_keep_adding_inherits_the_contexts_too() {
    let config = Config {
        inherit_context: true,
        ..keeping()
    };
    let (_dir, mut model) = workdir_model("A\n", config);
    keys(&mut model, "oB @c<CR>");
    let text = model.edit.as_ref().map(|d| d.field.text().to_owned());
    assert_eq!(text.as_deref(), Some(" @c"));
}

// Insert takes `<C-h>` and the readline editing keys of the command
// line.
#[test]
fn insert_takes_c_h_and_the_readline_keys() {
    let rows = [
        ("<C-h> deletes", "Buy abc<C-h>", ("Buy ab", 6)),
        ("<C-a> goes to the start", "Buy abc<C-a>", ("Buy abc", 0)),
        ("<C-e> goes to the end", "Buy abc<C-a><C-e>", ("Buy abc", 7)),
        ("<A-b> goes back a word", "Buy abc<A-b>", ("Buy abc", 4)),
        ("<A-f> goes forward", "Buy abc<C-a><A-f>", ("Buy abc", 3)),
        ("<C-k> deletes to the end", "Buy abc<A-b><C-k>", ("Buy ", 4)),
        ("<A-d> deletes a word", "Buy abc<C-a><A-d>", (" abc", 0)),
        ("<C-d> deletes", "Buy abc<C-a><C-d>", ("uy abc", 0)),
    ];
    for (name, typed, want) in rows {
        let dir = workdir(LIST);
        let mut model = model_of(dir.path());
        keys(&mut model, &format!("cc{typed}"));
        let field = &model.edit.as_ref().expect("insert is open").field;
        let cursor = field.chars(field.cursor());
        assert_eq!((field.text(), cursor), want, "{name}");
    }
}

#[test]
fn a_dependent_task_starts_with_the_dep_after_the_prefill() {
    let todo = "A +x id:k3f9\nB\n";
    for (case, todo, keys_, want) in [
        ("id and project", todo, "go", " +x dep:k3f9"),
        ("nothing to depend on", "", "go", ""),
        ("not an id", "C id:old/key\n", "go", " dep:t001"),
    ] {
        assert_eq!(opened(alone(), todo, keys_), want, "{case}");
    }
}

#[test]
fn a_dependent_task_waits_for_the_id_the_other_will_get() {
    let text = opened(alone(), "A\nB\n", "jgo");
    assert!(text.starts_with(" dep:") && text.len() == 9, "{text:?}");
}

#[test]
fn a_dependent_task_of_an_untouched_draft_writes_nothing() {
    let (dir, mut model) = workdir_model("A\nB\n", alone());
    keys(&mut model, "go<CR>");
    assert!(model.cursor_at().is_none(), "still in INSERT");
    assert_eq!(todo_of(dir.path()), "A\nB\n");
}

#[test]
fn a_prerequisite_draft_names_the_task_it_blocks() {
    let (_dir, mut model) = workdir_model("A\nB id:k3f9\n", alone());
    let said = |m: &Model| m.blocking();
    keys(&mut model, "gO");
    assert_eq!(said(&model).as_deref(), Some("blocks A"));
    keys(&mut model, "<Esc>");
    keys(&mut model, "jgO");
    assert_eq!(said(&model).as_deref(), Some("blocks B"));
    keys(&mut model, "<Esc>");
    assert_eq!(said(&model), None);
    keys(&mut model, "O");
    assert_eq!(said(&model), None);
}

/// A model over `todo` and an archive, with the archive rows shown and
/// the cursor on the row after `down` presses of `j`.
fn with_archive(
    todo: &str,
    done: &str,
    down: &str,
) -> (tempfile::TempDir, Model) {
    let dir = workdir(todo);
    fs::write(dir.path().join("done.txt"), done).unwrap();
    let config = Config {
        hidden_tasks: Vec::new(),
        ..alone()
    };
    let mut model = started(deps(dir.path(), config));
    if !down.is_empty() {
        keys(&mut model, down);
    }
    (dir, model)
}

fn field_of(model: &Model) -> Option<String> {
    model.edit.as_ref().map(|d| d.field.text().to_owned())
}

// What `dep` does: a done task in the todo file is a prerequisite and
// waits like any other task, and an archived one is a prerequisite with
// an id, never one without, and never waits.
#[test]
fn a_linked_task_of_a_done_task_in_the_todo_file_links() {
    let todo = "x 2026-09-01 A id:k3f9\nx 2026-09-01 B\n";
    let (_dir, mut model) = with_archive(todo, "", "");
    keys(&mut model, "go");
    assert_eq!(field_of(&model).as_deref(), Some(" dep:k3f9"));
    keys(&mut model, "<Esc>");
    keys(&mut model, "jgo");
    let text = field_of(&model).unwrap();
    assert!(text.starts_with(" dep:") && text.len() == 9, "{text:?}");
    keys(&mut model, "<Esc>");
    keys(&mut model, "gO");
    assert_eq!(model.blocking().as_deref(), Some("blocks B"));
}

#[test]
fn a_dependent_task_of_an_archived_task_follows_dep() {
    let (dir, mut model) =
        with_archive("Open\n", "x 2026-09-01 Old id:o1d2\n", "j");
    keys(&mut model, "go");
    assert_eq!(field_of(&model).as_deref(), Some(" dep:o1d2"));
    keys(&mut model, "New<CR>");
    assert!(todo_of(dir.path()).ends_with(" New dep:o1d2 id:t001\n"));

    let (dir, mut model) = with_archive("Open\n", "x 2026-09-01 Old\n", "j");
    keys(&mut model, "go");
    assert_eq!(field_of(&model), None);
    assert_eq!(
        model.message.text(),
        Some("Old is archived and has no id — x reopens it first")
    );
    assert_eq!(todo_of(dir.path()), "Open\n");
}

#[test]
fn a_prerequisite_task_of_an_archived_task_is_refused() {
    let (dir, mut model) =
        with_archive("Open\n", "x 2026-09-01 Old id:o1d2\n", "j");
    keys(&mut model, "gO");
    assert_eq!(field_of(&model), None);
    assert_eq!(model.message.text(), Some("Old is archived — x reopens it"));
    assert_eq!(todo_of(dir.path()), "Open\n");
}

#[test]
fn the_status_line_names_the_start_of_the_text_in_24_cells() {
    for (text, want) in [
        ("A rather long text of a task", "A rather long text of a…"),
        ("漢字漢字漢字漢字漢字漢字漢字", "漢字漢字漢字漢字漢字漢…"),
        ("+p @c k:v", "+p @c k:v"),
        ("+proj @ctx due:2026-10-20", "+proj @ctx due:2026-10-…"),
    ] {
        let (_dir, mut model) = workdir_model(&format!("{text}\n"), alone());
        keys(&mut model, "gO");
        assert_eq!(
            model.blocking().as_deref(),
            Some(format!("blocks {want}").as_str()),
            "{text}"
        );
    }
}

#[test]
fn an_archived_task_of_only_labels_is_named_by_its_tags() {
    let (_dir, mut model) =
        with_archive("Open\n", "x 2026-09-01 +p id:o1d2\n", "j");
    keys(&mut model, "gO");
    assert_eq!(
        model.message.text(),
        Some("+p id:o1d2 is archived — x reopens it")
    );
    let (_dir, mut model) = with_archive("Open\n", "x 2026-09-01 +p\n", "j");
    keys(&mut model, "go");
    assert_eq!(
        model.message.text(),
        Some("+p is archived and has no id — x reopens it first")
    );
}

#[test]
fn the_field_shows_its_number_only_with_the_numbers_on() {
    // a new task's field has no number yet; a replaced task's is 0 away
    for (numbers, typed, want) in [
        (LineNumbers::Off, "jcc", "│                            │"),
        (
            LineNumbers::Absolute,
            "jcc",
            "│  2                         │",
        ),
        (
            LineNumbers::Relative,
            "jcc",
            "│  0                         │",
        ),
        (LineNumbers::Relative, "o", "│                            │"),
    ] {
        let config = Config {
            line_numbers: numbers,
            ..alone()
        };
        let (_dir, mut model) = workdir_model("one\ntwo\nthree\n", config);
        model.update(Msg::Resize(30, 8));
        keys(&mut model, typed);
        assert_eq!(screen(&model, 30, 8)[2], want, "{numbers:?} {typed}");
    }
}

// An id on two lines is text, so the field keeps the cursor off it with a
// gap; the gap alone is no change.
#[test]
#[expect(clippy::too_many_lines, reason = "a table")]
fn a_field_opens_a_gap_before_a_twins_id() {
    const EMPTY: &str = "empty task — use <C-g>, then dd to delete";
    let t = "x 2026-09-01 Twin id:k\n";
    let s = "";
    let a = "(A) id:k";
    let d = "x 2026-12-01 id:k";
    let fix = "(A) Fix id:k";
    // `A` stops before the last `id:`, so against the end of the first
    let two = "id:k id:j";
    // the line, the line below it, the keys, the field then, and the line
    // after `<Esc>`
    for (line, below, typed, shows, want) in [
        ("id:k", t, "A!", "! id:k", "! id:k"),
        ("id:k", t, "i!", "! id:k", "! id:k"),
        ("id:k", t, "I!", "! id:k", "! id:k"),
        (a, t, "A!", "(A) ! id:k", "(A) ! id:k"),
        (a, t, "i!", "(A) ! id:k", "(A) ! id:k"),
        (d, t, "A!", "x 2026-12-01 ! id:k", "x 2026-12-01 ! id:k"),
        ("x id:k", t, "I!", "x ! id:k", "x ! id:k"),
        ("id:k Fix", t, "i!", "! id:k Fix", "! id:k Fix"),
        ("id:k Fix", t, "I!", "! id:k Fix", "! id:k Fix"),
        ("id:k Fix", t, "A!", "id:k Fix!", "id:k Fix!"),
        (a, t, "I!", "!(A) id:k", "!(A) id:k"),
        ("id:k", t, "A", " id:k", "id:k"),
        ("id:k", t, "A!<BS>", " id:k", "id:k"),
        (a, t, "I!<BS>", a, a),
        ("id:k", s, "A!", "! id:k", "! id:k"),
        ("id:k", s, "cc!", "! id:k", "! id:k"),
        (a, s, "A!", "(A) ! id:k", "(A) ! id:k"),
        (a, s, "cc!", "(A) ! id:k", "(A) ! id:k"),
        ("id:k", t, "cc", " id:k", "id:k"),
        ("id:k", s, "cc", " id:k", "id:k"),
        (a, t, "cc", "(A)  id:k", a),
        (a, s, "cc", "(A)  id:k", a),
        ("+p @c", s, "cc", " +p @c", "+p @c"),
        (fix, t, "cc", "(A)  id:k", fix),
        (fix, s, "cc", "(A)  id:k", fix),
        (two, t, "Ax", "id:k x id:j", "id:k x id:j"),
        (two, t, "A!", "id:k ! id:j", "id:k ! id:j"),
        (two, t, "A", "id:k  id:j", two),
        (two, t, "A<BS>", two, two),
        ("F id:k id:j", t, "Ax", "F id:k x id:j", "F id:k x id:j"),
        ("id:k id:k", t, "Ax", "id:k x id:k", "id:k x id:k"),
        (
            "(A) id:k id:j",
            t,
            "Ax",
            "(A) id:k x id:j",
            "(A) id:k x id:j",
        ),
        // the id of a twin is still text, and so is the gap before it
        ("id:k", t, "A<Right>!", " !id:k", " !id:k"),
        ("id:k", t, "A<C-d>!", "!id:k", "!id:k"),
    ] {
        let case = format!("{line:?} {typed} {below:?}");
        let todo = format!("{line}\n{below}");
        let (dir, mut model) = with_archive(&todo, "", "");
        keys(&mut model, typed);
        assert_eq!(field_of(&model).as_deref(), Some(shows), "{case}");
        keys(&mut model, "<Esc>");
        let after = format!("{want}\n{below}");
        assert_eq!(todo_of(dir.path()), after, "{case}");
        let refused = shows.starts_with("(A)  ") && line == fix;
        assert_eq!(model.cursor_at().is_some(), refused, "{case}");
        if line == want {
            let said = refused.then_some(EMPTY);
            assert_eq!(model.message.text(), said, "{case}");
        }
    }
}

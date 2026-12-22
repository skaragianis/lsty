use std::{fs, sync::Arc, time::Duration};

use lsty_core::{
    config::{Config, Hidden},
    errs::{Clause, Code, Error, Fail, Msg, Notice, Nr, Settle, Source},
    ops::{FileRecord, LIST_CHANGED},
    todotxt::Priority,
};

use crate::{
    actions::stepped,
    focus::Focus,
    messages::Tone,
    model::Model,
    test_util::{
        alone, cursor_text, held_lock, instant, keys, model_of, model_with,
        press, todo_of, workdir,
    },
};

const LIST: &str = "A +p\nB +p\n(A) C +p\nD +p\nE +p\n";

fn letter(c: u8) -> Option<Priority> {
    Priority::new(c)
}

/// Current priority, last letter, raised: the priority after.
type Step = (&'static str, Option<u8>, u8, bool, Option<u8>);

const STEPS: [Step; 10] = [
    ("none raised", None, b'C', true, Some(b'C')),
    ("last raised", Some(b'C'), b'C', true, Some(b'B')),
    ("B raised", Some(b'B'), b'C', true, Some(b'A')),
    ("A raised", Some(b'A'), b'C', true, None),
    ("past the range raised", Some(b'E'), b'C', true, Some(b'C')),
    ("none lowered", None, b'C', false, Some(b'A')),
    ("A lowered", Some(b'A'), b'C', false, Some(b'B')),
    ("last lowered", Some(b'C'), b'C', false, None),
    ("past the range lowered", Some(b'E'), b'C', false, None),
    ("none lowered, range A", None, b'A', false, Some(b'A')),
];

#[test]
fn the_priority_cycle() {
    for (name, cur, last, forward, want) in STEPS {
        let got = stepped(
            cur.and_then(letter),
            letter(last).unwrap_or(Priority::A),
            forward,
        );
        assert_eq!(got, want.and_then(letter), "{name}");
    }
}

/// The lines of a file that the record does not report, before and
/// after: they must be the same lines in the same order.
type Lines<'a> = Vec<&'a Arc<[u8]>>;

fn unreported(record: &FileRecord) -> (Lines<'_>, Lines<'_>) {
    let before: Vec<usize> = record
        .changes
        .iter()
        .filter_map(|c| c.nr_before)
        .map(Nr::index)
        .collect();
    let after: Vec<usize> = record
        .changes
        .iter()
        .filter_map(|c| c.nr_after)
        .map(Nr::index)
        .collect();
    (keep(record.pre(), &before), keep(record.post(), &after))
}

fn keep<'a>(lines: &'a [Arc<[u8]>], skip: &[usize]) -> Lines<'a> {
    lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !skip.contains(i))
        .map(|(_, line)| line)
        .collect()
}

/// One write: the todo file, the done file, the config, the keys.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    Config,
    &'static str,
);

fn cases() -> Vec<Case> {
    let archive = Config {
        hidden_tasks: Vec::new(),
        ..alone()
    };
    let auto = Config {
        auto_archive: true,
        ..alone()
    };
    let spawn = "A\nPay rec:1w due:2026-09-30\nB\nC\n";
    vec![
        ("t", LIST, "", alone(), "jt"),
        ("x", LIST, "", alone(), "jx"),
        ("T", "A started:2026-09-29T0800Z\nB\n", "", alone(), "T"),
        ("stop", "A started:2026-09-29T0800Z\nB\n", "", alone(), "t"),
        ("dd", LIST, "", alone(), "jdd"),
        ("2dd", LIST, "", alone(), "j2dd"),
        ("<C-a>", LIST, "", alone(), "j<C-a>"),
        ("<C-x>", LIST, "", alone(), "j<C-x>"),
        ("2t", LIST, "", alone(), "j2t"),
        ("3<C-a>", LIST, "", alone(), "j3<C-a>"),
        ("3+", LIST, "", alone(), "j3+"),
        ("-", LIST, "", alone(), "j-"),
        ("2x", LIST, "", alone(), "j2x"),
        ("restore", LIST, "x 2026-09-01 Old\n", archive, "jjjjjx"),
        ("spawn", spawn, "", alone(), "jx"),
        ("archive", LIST, "", auto, "jx"),
        ("gO", "2026-01-01\n", "", alone(), "gOPre<CR>"),
        ("x on owner: alone", "owner:bob\n", "", alone(), "x"),
    ]
}

#[test]
fn a_write_changes_only_the_lines_it_reports() {
    for (name, todo, done, config, strokes) in cases() {
        let dir = workdir(todo);
        if !done.is_empty() {
            fs::write(dir.path().join("done.txt"), done)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        let mut model = model_with(dir.path(), config);
        keys(&mut model, strokes);
        let Some(record) = model.hist.undo.last().map(|s| &s.rec) else {
            panic!("{name}: nothing was written");
        };
        assert!(!record.files.is_empty(), "{name}");
        for file in &record.files {
            let (before, after) = unreported(file);
            assert_eq!(before, after, "{name}: {:?}", file.source);
        }
    }
}

// The check itself notices a line that changed unreported.
#[test]
fn the_check_of_reported_lines_sees_an_extra_change() {
    let record = FileRecord::new(
        Source::Todo,
        vec![b"A".as_slice().into(), b"B".as_slice().into()],
        vec![b"A".as_slice().into(), b"X".as_slice().into()],
        Vec::new(),
        Vec::new(),
    );
    let (before, after) = unreported(&record);
    assert_ne!(before, after);
}

#[test]
fn a_write_keeps_the_undo_record_and_the_cursor_on_its_task() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "jj<C-a>");
    assert_eq!(model.hist.undo.len(), 1);
    assert_eq!(model.cursor, 2);
    assert_eq!(model.message.tone, Tone::Notice);
    press(&mut model, "dd");
    assert_eq!(model.hist.undo.len(), 2);
    assert_eq!(model.cursor, 2, "the next shown task");
    assert_eq!(todo_of(dir.path()), "A +p\nB +p\n\nD +p\nE +p\n");
}

// The file is `C +p`, `A`, `E +p`, `B`, `D +p`; the sorted view is
// alphabetical, the filtered one holds the `+p` tasks.
const LANDINGS: [(&str, &str, &str); 19] = [
    ("middle", "jjdd", "B"),
    ("last row", "Gdd", "B"),
    ("first row", "dd", "A"),
    ("count", "j3dd", "D +p"),
    ("count to the end", "jjj3dd", "E +p"),
    ("visual range", "jVjjd", "D +p"),
    ("visual range upwards", "jjjVkkd", "D +p"),
    ("all rows", "VGd", ""),
    ("repeated", "jjdd.", "D +p"),
    ("command", "jj:del 3<CR>", "B"),
    ("command, a list", "jj:del 2,3<CR>", "B"),
    ("command, the first", ":del 1<CR>", "A"),
    ("redo", "jjdduk<C-r>", "B"),
    (
        "sorted, not the line below",
        ":sort alpha<CR>ggjjdd",
        "D +p",
    ),
    ("sorted, last row", ":sort alpha<CR>Gdd", "D +p"),
    ("sorted, first row", ":sort alpha<CR>ggdd", "B"),
    ("sorted, a count", ":sort alpha<CR>gg3dd", "D +p"),
    ("filtered", "/+p<CR>jdd", "D +p"),
    ("filtered, last row", "/+p<CR>Gdd", "E +p"),
];

// After a delete, by key, by command or by redo, the cursor is on the
// nearest row below the deleted ones in the view that is left, else the
// nearest above.
#[test]
fn a_delete_puts_the_cursor_on_the_row_below() {
    for (name, typed, want) in LANDINGS {
        let dir = workdir("C +p\nA\nE +p\nB\nD +p\n");
        let mut model = model_of(dir.path());
        keys(&mut model, typed);
        assert_eq!(cursor_text(&model), want, "{name}");
    }
}

// The top of the view stays where it was, and the cursor stays on its
// row, which holds the next task of the view.
#[test]
fn a_delete_keeps_the_top_of_a_sorted_view() {
    let names: Vec<_> = (1..=60).rev().map(|n| format!("i{n:02}")).collect();
    let list = names.join("\n") + "\n";
    // Where the cursor is when it deletes.
    for (name, set) in [("middle", "zt5j"), ("top", "zt"), ("bottom", "zb")] {
        let dir = workdir(&list);
        let mut model = model_of(dir.path());
        keys(&mut model, ":sort alpha<CR>gg25j");
        keys(&mut model, set);
        let (top, cursor) = (model.top, model.cursor);
        keys(&mut model, "dd");
        assert_eq!(model.cursor, cursor, "{name}");
        assert_eq!(model.top, top, "{name}");
    }
}

/// The files drawn, the keys, the files they find, and one more: what is
/// being checked, or the files they leave and perhaps ` says ` what is said.
/// Files are the todo file, then the done file after a `|`.
type Aimed = (&'static str, &'static str, &'static str, &'static str);

const ALPHA_TAGGED: &str = "Alpha +outside\nB\n";
/// A done task a count or selection takes and does not write: a selection
/// checks it, a count does not.
const DONE_B: &str = "x 2026-09-01 D\nB\n";

/// The prompts the file changed under: they stay open with their text, and
/// a second `<CR>` is refused as the first was.
const PROMPTED: &[Aimed] = &[
    ("A\nB\nC\n", "gdfri<CR><CR>", "A2\nB\nC\n", "a prompt"),
    (
        "A\nB\nC\n",
        "vjgdfri<CR><CR>",
        "A\nB2\nC\n",
        "a prompt on a selection",
    ),
];

const REFUSED: &[Aimed] = &[
    (
        DONE_B,
        "2x",
        "x 2026-09-01 D\nx 2026-09-01 D\nB\n",
        "identical done twins",
    ),
    ("A\nB\nC\n", "vjx", "A\nB2\nC\n", "a selection"),
    (
        "A\nB\nC\n",
        "vj:show<CR>",
        "A\nB2\nC\n",
        "show on a selection",
    ),
    ("A\nB\nC\n", "vjJ", "A\nB2\nC\n", "a block"),
    ("Alpha\nB\n", "x", ALPHA_TAGGED, "tagged"),
    ("Alpha\nB\n", "dd", ALPHA_TAGGED, "tagged"),
    (
        "Alpha\nB\n",
        "zi<C-w>2x",
        ALPHA_TAGGED,
        "from the detail panel",
    ),
    ("Alpha\nB\n", "t", ALPHA_TAGGED, "tagged"),
    ("Alpha\nB\n", "J", ALPHA_TAGGED, "tagged"),
    (
        "Alpha\nB\n",
        "J",
        "Alpha\nB +outside\n",
        "what it goes past",
    ),
    ("Alpha\nB\n", ":do 1<CR>", ALPHA_TAGGED, "by its number"),
    (
        "Alpha\nB\n",
        ":show 1<CR>",
        ALPHA_TAGGED,
        "show by its number",
    ),
    ("Alpha\n", "x", "Alpha  \n", "white space"),
    ("(B) Alpha\n", "<C-x>", "(A) Alpha\n", "a stale priority"),
    ("(B) Alpha\n", "<C-a>", "(C) Alpha\n", "a stale priority"),
    ("caf\u{e9} A\n", "x", "caf\u{e8} A\n", "one byte"),
    ("A\nB\n", "x", "B\n", "gone"),
    ("A\nB\nC\n", "x", "C\nB\nA\n", "reordered"),
    ("A\nB\nC\n", "x", "A\nC\nB\n", "another pair reordered"),
    ("A\nB\n", "x", "A\nA\nB\n", "a twin came"),
    ("A\nA\nB\n", "x", "A\nB\n", "a twin went"),
    (DONE_B, "vjx", "B\n", "a selection, unwritten"),
    (
        "|x 2026-09-01 Old\n",
        "x",
        "|x 2026-09-01 Old +k\n",
        "archived, changed",
    ),
];

const COPY: &str = "Copy\nA\nB\n";
const WRITTEN: &[Aimed] = &[
    (
        "Call +a\nO\n",
        "x",
        "Call +b\nCall +a\nO\n",
        "Call +b\n{D}Call +a\nO\n",
    ),
    ("Alpha\n", "x", "New\nAlpha\n", "New\n{D}Alpha\n"),
    ("Alpha\n", "x", "Alpha\r\n", "{D}Alpha\r\n"),
    ("Alpha\n", ":do 1<CR>", "New\nAlpha\n", "New\n{D}Alpha\n"),
    ("Alpha\n", "zi<C-w>2x", "New\nAlpha\n", "New\n{D}Alpha\n"),
    ("Z\nA\nB\n", "jx", "A\nB\n", "{D}A\nB\n"),
    (
        "caf\u{e9} A\n",
        "x",
        "X\ncaf\u{e9} A\n",
        "X\n{D}caf\u{e9} A\n",
    ),
    ("(B) A\n", "<C-a>", "N\n(B) A\n", "N\n(A) A\n"),
    ("A\nA\nB\n", "x", "Z\nA\nA\nB\n", "Z\n{D}A\nA\nB\n"),
    ("\nA\nB\n", "x", "A\n\nB\n", "{D}A\n\nB\n"),
    ("\nAlpha\n", "x", "Alpha\n\n\n", "{D}Alpha\n\n\n"),
    ("A\nB\n", "x", "A\nB\nC\n", "{D}A\nB\nC\n"),
    ("A\nB\n", "J", "N\nA\nB\n", "N\nB\nA\n"),
    ("A\nB\n", "dd", "N\nA\nB\n", "N\n\nB\n"),
    (
        "x 2026-09-01 A\n",
        ":do 1<CR>",
        "N\nx 2026-09-01 A\n",
        "N\nx 2026-09-01 A\n says 2 is already done",
    ),
    (
        COPY,
        "yyjp",
        "Copy\nA +k\nB\n",
        "Copy\nA +k\n2026-09-29 Copy id:t001\nB\n",
    ),
    (
        COPY,
        "yyjp",
        "N\nCopy\nA\nB\n",
        "N\nCopy\nA\n2026-09-29 Copy id:t001\nB\n",
    ),
    (
        COPY,
        "yyjp",
        "Copy\nB\n",
        "Copy\n2026-09-29 Copy id:t001\nB\n",
    ),
    ("A\n  \nB\n", ":del 2<CR>", "N\nA\n  \nB\n", "N\nA\n  \n\n"),
    // the second row of a filtered list, a place that is not its line
    (
        "A\nB +x\nC +x\n",
        "/+x<CR>:del 2<CR>",
        "N\nA\nB +x\nC +x\n",
        "N\nA\nB +x\n\n",
    ),
    (
        "|x 2026-09-01 Old\n",
        "x",
        "|x 2026-09-02 New\nx 2026-09-01 Old\n",
        "Old\n|x 2026-09-02 New\n\n",
    ),
    (
        "A\n|Rec rec:1w\n",
        ":set auto_archive<CR>:do 1 done:1<CR>",
        "A\n|N\nRec rec:1w\n",
        "{D}A\n2026-09-29 Rec rec:1w due:2026-10-06 id:t001\n\
         |N\n{D}Rec rec:1w\n",
    ),
    (
        "A\n|x 2026-09-01 Z\nOther rec:1w\n",
        ":set auto_archive<CR>VGx",
        "N\nA\n|x 2026-09-01 Z\nOther rec:1w\n",
        "N\n\n|x 2026-09-01 Z\nOther rec:1w\n{D}A\n",
    ),
    (
        "|x 2026-09-01 Old task that goes on and on\n",
        "V:Wontdo<CR>",
        "N id:n\n|x 2026-09-01 Old task that goes on and on\n",
        "N id:n\n|x 2026-09-01 Old task that goes on and on\n \
         says Old task that goes on a… is archived",
    ),
    // a refused line names its task in the reading the refusal shows
    (
        "|x 2026-09-01 Old\n",
        "V:wontdo<CR>",
        "|x 2026-09-01 N\nx 2026-09-01 Old\n",
        "|x 2026-09-01 N\nx 2026-09-01 Old\n says Old is archived",
    ),
    (
        "x 2026-09-29 A\n",
        "V:wontdo<CR>",
        "B\nC\nx 2026-09-29 A\n",
        "B\nC\nx 2026-09-29 A\n says 3 is done",
    ),
];

/// A model on the files `shown`, with `outside` written and not read.
fn ahead(shown: &str, outside: &str) -> (tempfile::TempDir, Model) {
    let dir = workdir("");
    let write = |files: &str| {
        let (todo, done) = files.split_once('|').unwrap_or((files, ""));
        for (name, text) in [("todo.txt", todo), ("done.txt", done)] {
            fs::write(dir.path().join(name), latin(text))
                .unwrap_or_else(|e| panic!("{e}"));
        }
    };
    write(shown);
    let config = Config {
        hidden_tasks: vec![Hidden::Later],
        ..alone()
    };
    let model = model_with(dir.path(), config);
    write(outside);
    (dir, model)
}

/// The two files, as a case writes them.
fn files_of(dir: &tempfile::TempDir) -> Vec<u8> {
    let read = |name| fs::read(dir.path().join(name)).unwrap_or_default();
    let mut files = read("todo.txt");
    let done = read("done.txt");
    if !done.is_empty() {
        files.push(b'|');
        files.extend(done);
    }
    files
}

// A key aims from the list shown, whatever the files have become under the
// lock: a line that only shifted is written where it stands now, and anything
// else writes nothing and asks to look again. Bytes that are not UTF-8 count
// like any others.
#[test]
fn a_key_aims_from_the_list_it_was_pressed_on() {
    // A prompt says what a field says, and keeps its text.
    let rows = (REFUSED.iter().map(|row| (row, None)))
        .chain(PROMPTED.iter().map(|row| (row, Some("fri"))));
    for ((shown, typed, outside, name), kept) in rows {
        let (dir, mut model) = ahead(shown, outside);
        keys(&mut model, typed);
        assert_eq!(files_of(&dir), latin(outside), "{name}");
        let words = kept.map_or(LIST_CHANGED, |_| Notice::Refused.words());
        let said = (model.message.tone, model.message.text());
        assert_eq!(said, (Tone::Alert, Some(words)), "{name}");
        assert_eq!(model.hist.undo.len(), 0, "{name}");
        let panel = typed.contains("<C-w>2");
        assert_eq!(model.focus == Focus::Detail, panel, "{name}");
        let text = model.line.as_ref().map(|l| l.field.text());
        assert_eq!(text, kept, "{name}: the text a prompt keeps");
        assert!(model.visual.is_none(), "{name}: a selection ends");
        let stays =
            !typed.starts_with('v') || cursor_text(&model).starts_with('B');
        assert!(stays, "{name}: the cursor stays on its task");
        let read = |f| fs::read(dir.path().join(f)).unwrap_or_default();
        let shown =
            (model.snap.todo().to_bytes(), model.snap.done().to_bytes());
        assert_eq!(
            shown,
            (read("todo.txt"), read("done.txt")),
            "{name}: read"
        );
    }
}

#[test]
fn a_key_on_a_line_that_only_shifted_writes_where_it_stands() {
    for (shown, typed, outside, want) in WRITTEN {
        let (dir, mut model) = ahead(shown, outside);
        keys(&mut model, typed);
        let (want, says) = want.split_once(" says ").unwrap_or((want, ""));
        let said = model.message.text().unwrap_or_default();
        assert!(said.contains(says), "{typed} {outside}: {said}");
        let want = latin(&want.replace("{D}", "x 2026-09-29 "));
        assert_eq!(files_of(&dir), want, "{typed} {outside}");
        let shown =
            (model.snap.todo().to_bytes(), model.snap.done().to_bytes());
        let read = |f| fs::read(dir.path().join(f)).unwrap_or_default();
        let files = (read("todo.txt"), read("done.txt"));
        assert_eq!(shown, files, "{typed} {outside}: read");
    }
}

/// The bytes of `text`, each `char` one byte, as a file that is not UTF-8 has.
fn latin(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(c as u32).unwrap_or(b'?'))
        .collect()
}

/// `gD` over a task drawn due tomorrow, pressed once the day changed: the
/// core passes it over, and the key says why.
#[test]
fn a_due_today_on_a_new_day_says_why_it_changed_nothing() {
    let dir = workdir("Rent due:2026-09-30\n");
    let mut model = model_of(dir.path());
    keys(&mut model, "g");
    let then = instant("2026-09-30T09:00:00Z");
    model.deps.now = Box::new(move || then);
    keys(&mut model, "D");
    assert_eq!(model.message.text(), Some("1 task already due"));
}

#[test]
fn a_refused_write_changes_nothing_and_records_nothing() {
    let dir = workdir("A\nx 2026-09-29 B\nC id:c\nD dep:c\n");
    let before = todo_of(dir.path());
    let mut model = model_of(dir.path());
    press(&mut model, "3t");
    assert_eq!(model.message.text(), Some(Notice::SomeDone.words()));
    assert_eq!(model.message.tone, Tone::Alert);
    keys(&mut model, "jjjx");
    assert_eq!(model.message.tone, Tone::Alert);
    assert_eq!(todo_of(dir.path()), before);
    assert_eq!(model.hist.undo.len(), 0);
    press(&mut model, "k");
    assert_eq!(model.message.tone, Tone::Notice, "a key clears the tone");
}

/// A write that stopped between its files says so before why, and names no
/// task: the message is not read as one that names lines of the list.
#[test]
fn a_stopped_write_is_a_failure_that_names_no_task() {
    let rows = [
        (
            Clause::Stopped(vec!["done.txt".into()], vec!["todo.txt".into()]),
            "done.txt was written, todo.txt was not; boom",
        ),
        (
            Clause::Pending(vec!["todo.txt".into()], Settle::Failed),
            "did not finish the write that stopped: todo.txt; boom",
        ),
    ];
    for (lead, want) in rows {
        let dir = workdir("A\n");
        let mut model = model_of(dir.path());
        let why = Fail::of(&std::io::Error::other("boom"));
        let said = Msg::default().with(lead).with(Clause::Fail(why));
        model.fail(&Error::new(Code::Io, said));
        assert_eq!(model.message.text(), Some(want));
        assert!(model.live.refused.0.is_none(), "{want}");
    }
}

#[test]
fn a_busy_lock_changes_nothing_and_records_nothing() {
    let dir = workdir("Buy\n");
    let config = Config {
        lock_timeout: Duration::from_millis(30),
        ..alone()
    };
    let mut model = model_with(dir.path(), config);
    let mut held = held_lock(dir.path());
    press(&mut model, "x");
    assert_eq!(
        model.message.text(),
        Some(
            "todo.txt is busy (locked by another writer) \
             — nothing changed, try again"
        )
    );
    assert_eq!(model.message.tone, Tone::Alert);
    assert_eq!(model.hist.undo.len(), 0);
    held.release().unwrap_or_else(|e| panic!("{}", e.message()));
    press(&mut model, "x");
    assert_eq!(todo_of(dir.path()), "x 2026-09-29 Buy\n");
}

#[test]
fn nothing_is_written_to_a_list_that_has_no_file() {
    let dir = workdir("");
    let mut model = model_of(dir.path());
    keys(&mut model, "xdd");
    assert!(!dir.path().join("todo.txt").exists());
    assert_eq!(model.hist.undo.len(), 0);
}

#[test]
fn the_state_decides_what_t_does() {
    let dir = workdir("A\n");
    let mut model = model_of(dir.path());
    let mut seen = Vec::new();
    for key in ["t", "t", "t", "x", "t"] {
        press(&mut model, key);
        seen.push(todo_of(dir.path()));
    }
    assert_eq!(
        seen,
        [
            "A started:2026-09-29T0900Z\n",
            "A\n",
            "A started:2026-09-29T0900Z\n",
            "x 2026-09-29 A started:2026-09-29T0900Z ended:2026-09-29T0900Z\n",
            "x 2026-09-29 A started:2026-09-29T0900Z ended:2026-09-29T0900Z\n",
        ]
    );
    assert_eq!(model.message.tone, Tone::Alert);
    assert_eq!(model.message.text(), Some("1 is done — x reopens it"));
    assert_eq!(model.hist.undo.len(), 4, "the refused t records nothing");
}

// A restored line lands hidden (it is blocked): the cursor goes to the
// one that was under it, which the pairing of before and after names.
#[test]
fn a_restore_leaves_the_cursor_on_its_own_line() {
    for (start, want) in [("jjj", "Old two"), ("jj", "Old one")] {
        let dir = workdir("A id:a1\nB\n");
        fs::write(
            dir.path().join("done.txt"),
            "x 2026-09-01 Old one dep:a1\nx 2026-09-02 Old two dep:a1\n",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let config = Config {
            hidden_tasks: vec![Hidden::Blocked],
            ..alone()
        };
        let mut model = model_with(dir.path(), config);
        keys(&mut model, start);
        keys(&mut model, ":restore done:2 done:1<CR>");
        let text = cursor_text(&model);
        assert!(text.contains(want), "{start}: {text}");
    }
}

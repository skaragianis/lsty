//! `x` and `T` over lines that share an id, against what the core does.

use std::fs;

use lsty_core::{
    config::Config,
    keys::{Action, Mode},
};
use tempfile::TempDir;

use crate::{
    hints::{dim, label},
    model::Model,
    test_util::{alone, deps, files, keys, reload, started, workdir},
};

/// `x` and `T` over lines that share an id: the files, whether finishing a
/// task archives it, the keys before, the key, and what a dim one says, but
/// for the `<Esc>` a selection takes before its `:id`. One that is lit writes.
type Twin = (
    (&'static str, &'static str),
    bool,
    &'static str,
    &'static str,
);

/// `todo.txt` of [`PAIR`].
const OPEN: &str = "Open\n";
/// `done.txt` with an id on two lines, below one open task.
const PAIR: &str = "x 2026-09-01 Pair id:u\nx 2026-09-01 Pair two id:u\n\
    x 2026-09-01 Lone id:o\n";
const ON_3: &str =
    "id:u is on 2 lines, also on 3 \u{2014} :id 2 gives one a new id";
const ON_3_OF_1: &str =
    "id:u is on 2 lines, also on 3 \u{2014} :id 1 gives one a new id";
const ON_4: &str =
    "id:u is on 2 lines, also on 4 \u{2014} :id 3 gives one a new id";
const ON_2_OF_3: &str =
    "id:u is on 2 lines, also on 2 \u{2014} :id 3 gives one a new id";
const ON_DONE_1: &str =
    "id:u is on 2 lines, also on done:1 \u{2014} :id 1 gives one a new id";
const ON_2: &str =
    "id:u is on 2 lines, also on 2 \u{2014} :id 1 gives one a new id";
const ON_1: &str =
    "id:u is on 2 lines, also on 1 \u{2014} :id 2 gives one a new id";

const TWO: (&str, &str) = ("A id:u\nB id:u\n", "");
const PLAIN: (&str, &str) = ("Plain\nA id:u\nB id:u\n", "");
const SPLIT: (&str, &str) = ("A id:u\nPlain\nB id:u\n", "");
const UNMARKED: (&str, &str) = ("", "A id:u\nx 2026-09-01 B id:u\n");
const HALF_DONE: (&str, &str) = ("A id:u\nx 2026-09-01 B id:u\n", "");
const REC: (&str, &str) = ("A rec:1d id:u\nB id:u\n", "");
const COPIED: (&str, &str) = ("A id:u\nB id:u\n", "x 2026-09-01 A id:u\n");
const WAITS: (&str, &str) = ("A id:u dep:c\nB id:u\nC id:c\n", "");
const DONE_TWO: (&str, &str) =
    ("x 2026-09-01 A id:u\nx 2026-09-01 B id:u\n", "");
const DONE_ONE: (&str, &str) = ("A id:u\n", "x 2026-09-01 B id:u\n");
const HALF: (&str, &str) = ("x 2026-09-01 A id:u\n", "x 2026-09-01 A id:u\n");
const HALF_TWIN: (&str, &str) = (
    "x 2026-09-01 A id:u\n",
    "x 2026-09-01 A id:u\nx 2026-09-01 B id:u\n",
);
const HALF_OLD: (&str, &str) = (
    "x 2026-09-01 A id:u\n",
    "x 2026-09-01 A id:u\nx 2026-08-01 A id:u\n",
);
const HALVES: (&str, &str) = (
    "x 2026-09-01 A id:u\nx 2026-09-01 B id:u\n",
    "x 2026-09-01 A id:u\nx 2026-09-01 B id:u\n",
);
const UNSAFE: (&str, &str) =
    ("", "x 2026-09-01 A id:a+b\nx 2026-09-01 B id:a+b\n");
const UNSAFE_ONE: (&str, &str) = ("", "x 2026-09-01 A id:a+b\n");
const PAIRED: (&str, &str) = (OPEN, PAIR);
const HALF_ON_3: &str =
    "id:u is on 2 lines, also on 3 \u{2014} :id 3 gives one a new id";
const UNSAFE_ON_2: &str =
    "id:a+b is on 2 lines, also on 2 \u{2014} :id 1 gives one a new id";
const BY_C: &str =
    "task 1 is blocked by 3 (C) \u{2014} :id 1 gives one a new id";

const ROWS: [(Twin, Option<&str>); 47] = [
    // `x` reopens: out of done.txt, whatever `auto_archive` says
    ((PAIRED, false, "j", "x"), Some(ON_3)),
    ((PAIRED, true, "j", "x"), Some(ON_3)),
    ((PAIRED, false, "jj", "x"), Some(ON_2_OF_3)),
    ((PAIRED, false, "jjj", "x"), None),
    ((PAIRED, false, "jjVj", "x"), Some(ON_2_OF_3)),
    ((PAIRED, false, "jVj", "x"), None),
    ((PAIRED, false, "jVjxugv", "x"), None),
    ((PAIRED, false, "jVjxu<Esc>ggj", "x"), Some(ON_3)),
    ((PAIRED, false, "ggVj", "x"), None),
    ((PAIRED, false, "j2", "x"), None),
    ((PAIRED, false, "jj2", "x"), Some(ON_2_OF_3)),
    ((PAIRED, false, "Gxggjj", "."), Some(ON_4)),
    ((PAIRED, false, "j<C-w>2", "x"), Some(ON_3)),
    ((PAIRED, false, "/two<CR>", "x"), Some(ON_DONE_1)),
    ((PAIRED, false, "j:id 2<CR>", "x"), None),
    ((DONE_ONE, false, "G", "x"), None),
    ((DONE_TWO, false, "", "x"), None),
    ((UNSAFE_ONE, false, "", "x"), None),
    ((UNSAFE, false, "", "x"), Some(UNSAFE_ON_2)),
    ((HALF_TWIN, false, "", "x"), Some(HALF_ON_3)),
    ((HALF, false, "", "x"), None),
    ((HALF_OLD, false, "", "x"), None),
    ((HALF_OLD, true, "", "x"), None),
    // only the core can tell that each takes its own half
    ((HALVES, false, "Vj", "x"), None),
    ((TWO, true, "VjxGVk", "x"), None),
    ((TWO, true, "Vjx<Esc>gg", "x"), Some(ON_2)),
    // `x` and `T` finish: out of todo.txt, where that archives
    ((TWO, true, "", "x"), Some(ON_2)),
    ((TWO, true, "", "T"), Some(ON_2)),
    ((TWO, true, "j", "T"), Some(ON_1)),
    ((TWO, false, "", "x"), None),
    ((TWO, false, "", "T"), None),
    // no other key moves it
    ((TWO, true, "", "t"), None),
    ((TWO, true, "", "gD"), None),
    ((TWO, true, "", "dd"), None),
    ((TWO, true, "", "J"), None),
    ((TWO, true, "", "<C-a>"), None),
    ((TWO, true, "Vj", "x"), None),
    ((TWO, true, "Vj", "T"), None),
    ((TWO, true, "2", "x"), None),
    ((PLAIN, true, "Vj", "x"), Some(ON_3)),
    // the held one first, or done already where it stays
    ((SPLIT, true, "Vj", "x"), Some(ON_3_OF_1)),
    // an open line in done.txt is reopened all the same
    ((UNMARKED, true, "", "x"), Some(ON_2)),
    ((HALF_DONE, true, "Vj", "x"), Some(ON_2)),
    ((REC, true, "", "x"), Some(ON_2)),
    ((COPIED, true, "", "x"), Some(ON_2)),
    ((WAITS, true, "", "x"), Some(BY_C)),
    ((WAITS, true, "", "T"), Some(ON_2)),
];

/// A key that takes a task out of its file is dim while another line with
/// its id would stay there, which refuses the write, and only then.
#[test]
fn a_key_that_leaves_a_twin_behind_is_dim() {
    for (((todo, done), archives, first, key), says) in ROWS {
        let name = format!("{key} on {todo:?} {done:?} {archives} {first}");
        let (dir, mut model) = twins((todo, done), archives);
        keys(&mut model, first);
        let action = match key {
            "T" => Action::Wontdo,
            "." => Action::Repeat,
            "t" => Action::ToggleStart,
            "gD" => Action::DueToday,
            "dd" => Action::Delete,
            "J" => Action::MoveTaskDown,
            "<C-a>" => Action::CyclePriority,
            _ => Action::ToggleComplete,
        };
        let answer = model.answers()(action);
        assert_eq!(dim(answer), says.is_some(), "{name}: {answer:?}");
        let before = files(dir.path());
        let selects = model.visual.is_some();
        keys(&mut model, key);
        let same = files(dir.path()) == before;
        assert_eq!(same, says.is_some(), "{name}: {:?}", model.message.text());
        let said = model.message.text().filter(|_| says.is_some());
        let id = if selects { "<Esc>, then :id" } else { ":id" };
        let says = says.map(|says| says.replace(":id", id));
        assert_eq!(said, says.as_deref(), "{name}");
    }
}

/// A list of the two files, with nothing hidden and the detail panel on.
fn twins((todo, done): (&str, &str), archives: bool) -> (TempDir, Model) {
    let dir = workdir(todo);
    fs::write(dir.path().join("done.txt"), done)
        .unwrap_or_else(|e| panic!("{e}"));
    let config = Config {
        hidden_tasks: Vec::new(),
        auto_archive: archives,
        show_detail: true,
        ..alone()
    };
    let model = started(deps(dir.path(), config));
    (dir, model)
}

/// Another program takes a twin away or adds one: the light of `x` is right
/// as soon as the list shows it, over a selection too.
#[test]
fn an_edit_outside_of_a_twin_changes_the_light() {
    let lone = "x 2026-09-01 Pair id:u\nx 2026-09-01 Lone id:o\n";
    for first in ["j", "jV"] {
        let (dir, mut model) = twins((OPEN, PAIR), false);
        keys(&mut model, first);
        for (done, want) in [(lone, false), (PAIR, true)] {
            fs::write(dir.path().join("done.txt"), done)
                .unwrap_or_else(|e| panic!("{e}"));
            reload(&mut model);
            let answer = model.answers()(Action::ToggleComplete);
            assert_eq!(dim(answer), want, "{first} {done:?}: {answer:?}");
            let word = label(Mode::Normal, Action::ToggleComplete, "", answer);
            assert_eq!(word, Some("reopen"), "{first} {done:?}");
        }
    }
}

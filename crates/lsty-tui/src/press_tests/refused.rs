//! What a key says when the rule refuses it.

use super::{OLD, THREE, TODO, TWO, watched};
use crate::{
    messages::Tone,
    test_util::{Board, files, keys},
};

const SORTED: &str = "sorted by priority — :sort manual for manual order";

/// The two files, the keys before, the key, what it says and whether as an
/// alert.
type Said = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    bool,
);

/// `x` reopens none of a pair, so no key over one says that it does.
fn over_a_pair() -> impl Iterator<Item = Said> {
    const PAIR: &str = "x 2026-09-01 P id:u\nx 2026-09-01 Q id:u\n";
    const TWIN: &str =
        "id:u is on 2 lines, also on 2 — :id 1 gives one a new id";
    // a done row of todo.txt, its half in done.txt beside the twin
    const HALF: &str = "x 2026-09-01 P id:u\n";
    const ON_3: &str =
        "id:u is on 2 lines, also on 3 — :id 3 gives one a new id";
    const UNSAFE: &str = "x 2026-09-01 P id:a+b\nx 2026-09-01 Q id:a+b\n";
    const UNSAFE_TWIN: &str =
        "id:a+b is on 2 lines, also on 2 — :id 1 gives one a new id";
    let keys = [
        "i", "A", "t", "T", "gd", "gt", "gD", "dd", "J", "<C-a>", "go", "x",
    ];
    keys.into_iter()
        .flat_map(|key| {
            [
                ("", PAIR, "", key, TWIN, true),
                ("", UNSAFE, "", key, UNSAFE_TWIN, true),
            ]
        })
        .chain(
            ["T", "t", "<C-a>", "x"]
                .map(|key| (HALF, PAIR, "", key, ON_3, true)),
        )
}

/// The keys refused on a closed task that `x` is refused on too, for the loop
/// it would be on: each says that refusal, none that `x` reopens it. No
/// `:undep` writes a line of the done file.
fn on_a_loop() -> impl Iterator<Item = Said> {
    const SHUT: &str = "P id:p dep:t\nx 2026-09-01 T id:t dep:p\n";
    const OPEN: &str = "P id:p dep:t\n";
    const DONE: &str = "x 2026-09-01 T id:t dep:p\n";
    const ON_SHUT: &str =
        "2 → 1 → 2 is a dependency cycle — use :undep 2 on 1 first";
    const ON_OPEN: &str =
        "2 → 1 → 2 is a dependency cycle — use :undep 1 on 2 first";
    // beside one that `x` reopens: it reopens neither, together
    const BESIDE: &str =
        "P id:p dep:t\nx 2026-09-01 T id:t dep:p\nx 2026-09-01 F\n";
    const PAIR: &str =
        "x 2026-09-01 P id:p dep:t\nx 2026-09-01 T id:t dep:p\n";
    const HALF: &str = "x 2026-09-01 P id:p dep:t\n";
    const HALF_SHUT: &str = "T id:t dep:p\nx 2026-09-01 P id:p dep:t\n";
    const HALVES: &str = "x 2026-09-01 P id:p\n";
    const OVER_IT: &str = "2 → 1 → 2 is a dependency cycle — use <Esc>, then :undep 2 on 1 first";
    const FROM_1: &str =
        "1 → 2 → 1 is a dependency cycle — use :undep 1 on 2 first";
    let shut = ["x", "t"].map(|key| (SHUT, "", "j", key, ON_SHUT, true));
    let beside = [
        (BESIDE, "", "j", "2T", ON_SHUT, true),
        (BESIDE, "", "j", "2x", ON_SHUT, true),
        (BESIDE, "", "jVj", "T", OVER_IT, true),
        (BESIDE, "", "jVj", "x", OVER_IT, true),
        (PAIR, "", "", "2T", FROM_1, true),
        (PAIR, "", "", "2x", FROM_1, true),
        // the other of the loop stays closed
        (PAIR, "", "j", "T", "2 is done — x reopens it", true),
        // the half an interrupted move left goes back with its task
        (HALVES, HALVES, "", "T", "1 is done — x reopens it", true),
        (HALF_SHUT, HALF, "jj", "T", ON_SHUT, true),
        // words that name no `x`
        (
            "",
            PAIR,
            "Vj",
            "d",
            "some are archived — nothing changed",
            true,
        ),
    ];
    let open = ["x", "t", "I", "dd", "gO"]
        .map(|key| (OPEN, DONE, "j", key, ON_OPEN, true));
    shut.into_iter().chain(beside).chain(open)
}

/// The step named acts on the tasks refused and on no other, wherever the
/// key was pressed: a key where it does, else its command with their numbers.
fn steps_to_them() -> impl Iterator<Item = Said> {
    const SHUT: &str = "x 2026-09-01 A\nx 2026-09-01 B\nC\n";
    const RANGE: &str = ":'<lt>,'>wontdo<CR>";
    const LAST: &str = "all are done — <Esc>gv, then x reopens them";
    const LAST_ONE: &str = "1 is done — <Esc>gv, then x reopens it";
    const COUNTED: &str = "all are done — :reopen 1,2 reopens them";
    const FROM_3: &str = "all are done — <Esc>, then :reopen 1,2 reopens them";
    const IN_BOTH: &str =
        "sorted by priority — <Esc><Esc>, then :sort manual for manual order";
    [
        // typed in NORMAL, away from the last selection
        (SHUT, "", "jVk<Esc>G", RANGE, LAST, true),
        (SHUT, "", "V<Esc>G", RANGE, LAST_ONE, true),
        // a count is gone with its key
        (SHUT, "", "", "2T", COUNTED, true),
        (SHUT, "", "Vj<Esc>k", "2T", COUNTED, true),
        (SHUT, "", "Vj", "T", "all are done — x reopens them", true),
        // no key of the sidebar reopens
        (SHUT, "", "Vj<Esc><C-w>3", RANGE, FROM_3, true),
        // the detail panel takes a command as it is
        (TWO, "", "s<C-w>2", "J", SORTED, false),
        (TWO, "", "sV<Esc><C-w>2gv", "J", IN_BOTH, false),
    ]
    .into_iter()
}

/// What each key says when the rule refuses it, and in which style. Now that
/// they ask the rule, a refusal must still reach the status line as before.
#[test]
fn a_refused_key_says_what_it_always_said() {
    const ONE: &str = "Old is archived — x reopens it";
    const OVER: &str = "Old is archived — <Esc>gv, then x reopens it";
    const NO_ID: &str = "Old is archived and has no id — x reopens it first";
    const SOME: &str = "some are archived — nothing changed";
    const DUE_DONE: &str = "A due:2026-09-29\nx 2026-09-01 B\n";
    const NUMBERS: &str = "the selected tasks are the only tasks — leave out the task numbers or ids";
    const BLOCKED: &str = "task 2 is blocked by 1 (A) — finish what it waits for first, or use :do --ignore-blocked";
    // a blank line first, with a block between the tasks
    const WAITS: &str = "\nA id:a\nB dep:a\nC dep:a\n";
    // on a cycle, where nothing it waits for can be finished first
    const LOOP: &str = "A id:a dep:b\nB id:b dep:a\n";
    const START: &str = "A started:2026-09-29T0900Z<CR>";
    const ON_IT: &str = "1 → 2 → 1 is a dependency cycle — use <C-g>, then :undep 1 on 2 first";
    const DEL: &str = "1 is done — use <Esc>, then :del 1";
    let one = ["a", "i", "I", "cc", "gO", "J", "K"];
    let one = one.map(|key| ("", OLD, "", key, ONE, true));
    let some = ["J", "K", "d", "gd", "gD"];
    let some = some.map(|key| (TODO, OLD, "vj", key, SOME, true));
    let rows = [
        ("", OLD, "v", "J", ONE, true),
        ("", OLD, "", "go", NO_ID, true),
        (DUE_DONE, "", "Vj", "gD", "already due today or done", true),
        (TODO, OLD, "", "2dd", SOME, true),
        (TODO, OLD, "<C-x>", "2.", SOME, true),
        (TODO, OLD, "gtk:v<CR>", "2.", SOME, true),
        (THREE, OLD, "vjJ<Esc>gg", "4.", SOME, true),
        // the line says what its key says, and keeps the selection too
        ("", OLD, "V", ":Wontdo<CR>", OVER, true),
        ("", OLD, "V", ":wontdo 5<CR>", NUMBERS, true),
        (TWO, "", "s", "J", SORTED, false),
        ("", OLD, "s", "K", SORTED, false),
        (TODO, "", "", "u", "nothing to undo", false),
        (TODO, "", "", "<C-r>", "nothing to redo", false),
        (TODO, "", "", "p", "nothing to paste", false),
        (TODO, "", "", "gx", "no link on this task", false),
        (TODO, OLD, "gtk:v<CR>j", ".", ONE, true),
        (WAITS, "", "jvj", "x", BLOCKED, true),
        (LOOP, "", "", START, ON_IT, true),
        // a done row reopening would empty is deleted, over a selection too
        ("x pri:A\n", "", "", ":pri 1 A<CR>", DEL, true),
        ("x pri:A\nB\n", "", "Vj", ":pri A<CR>", DEL, true),
    ];
    let rows = rows.into_iter().chain(one).chain(over_a_pair()).chain(some);
    let rows = rows.chain(on_a_loop()).chain(steps_to_them());
    for (todo, done, first, key, said, alert) in rows {
        let name = format!("{key} on {todo:?} {done:?} after {first}");
        let (dir, mut model, _) = watched((todo, done), &Board::default());
        keys(&mut model, first);
        let (before, lit) = (files(dir.path()), model.visual.is_some());
        keys(&mut model, key);
        assert_eq!(model.message.text(), Some(said), "{name}");
        assert_eq!(model.message.tone == Tone::Alert, alert, "{name}");
        assert_eq!(files(dir.path()), before, "{name}");
        assert_eq!(model.visual.is_some(), lit, "{name}: the selection");
    }
}

//! The checks of the `hints` property: the step a refusal names is the one
//! that works on the list shown.

use super::*;
use crate::{msg::Msg, test_util::screen};

/// What a blocked `t` or `x` says of the task it waits for `by`, and `then`.
fn on_cycle(by: &str, then: &str) -> String {
    format!("blocked by {by} (dependency cycle){then}")
}

/// A refusal over a blocker with an id lsty may not write names its row, or
/// its line when the Later switch hides it.
pub(super) fn a_blocker_no_id_finds_is_named_by_its_line() {
    let list = "A id:a dep:old/key\nB id:old/key dep:a";
    let hidden = format!("{list} t:2099-01-01");
    let undep = " — use :undep 1 on 2 first";
    let again = " — use :do 1 --ignore-blocked";
    each_says(&[
        (list, &["t"], on_cycle("2 (B)", undep)),
        (list, &["x"], on_cycle("2 (B)", again)),
        (list, &["V", "t"], on_cycle("2 (B)", "")),
        (
            list,
            &["j", "t"],
            on_cycle("1 (A)", " — use :undep 2 on 1 first"),
        ),
        (&hidden, &["t"], on_cycle("line 2 (B)", SWITCH)),
        (
            list,
            &["gD"],
            format!("1 → 2 → 1 is a dependency cycle{undep}"),
        ),
    ]);
}

/// A task whose id another line has too, which no `:undep` takes and no
/// `:do` archives alone, is given a new one; what runs is hinted as ever.
pub(super) fn a_blocked_twin_is_given_a_new_id() {
    let list = "A id:a dep:w\nB id:w dep:a\nC id:a";
    let hidden = "A id:a dep:w t:2099-01-01\nB id:w dep:a\nC id:a";
    let both = "A id:a dep:w\nC id:a dep:w\nB id:w";
    let undep = " — use :undep 1 on 2 first";
    let again = " — use :do 2 --ignore-blocked";
    let renew = " — :id 1 gives one a new id";
    let archive = ":set auto_archive<CR>";
    let all = ":set hidden_tasks=<CR>";
    each_says(&[
        (list, &["j", "t"], on_cycle("1 (A)", renew)),
        (list, &["t"], on_cycle("2 (B)", undep)),
        (list, &["j", "x"], on_cycle("1 (A)", again)),
        (hidden, &["t"], on_cycle("line 1 (A)", SWITCH)),
        (
            list,
            &["j", "gD"],
            format!("2 → 1 → 2 is a dependency cycle{renew}"),
        ),
        (list, &[archive, "x"], on_cycle("2 (B)", renew)),
        (list, &[archive, "j", "x"], on_cycle("1 (A)", again)),
        (both, &[archive, "x"], format!("blocked by 3 (B){renew}")),
        // over an archived line, a do of one task alone is not hinted
        (
            "B id:w\nC\nA id:a dep:w",
            &[archive, all, "j", "j", "V", "G", "x"],
            "blocked by 1 (B)  sort(manual)".to_owned(),
        ),
        (
            both,
            &[archive, "V", "j", "x"],
            "blocked by 3 (B) — finish what it waits for first, \
             or use :do --ignore-blocked"
                .to_owned(),
        ),
    ]);
}

/// Over a selection, which a `:id` would be of, the hint ends it first.
pub(super) fn a_selection_ends_before_a_new_id() {
    let list = "A id:a dep:w\nB id:w dep:a\nC id:a";
    let ended = " — <Esc>, then :id 1 gives one a new id";
    let archive = ":set auto_archive<CR>";
    each_says(&[
        (list, &[archive, "V", "j", "x"], on_cycle("2 (B)", ended)),
        (list, &["j", "V", "t"], on_cycle("1 (A)", ended)),
        (
            list,
            &["j", "V", "gD"],
            format!("2 → 1 → 2 is a dependency cycle{ended}"),
        ),
        (
            "A id:a dep:o/k\nB id:o/k dep:a\nC id:a",
            &["j", "V", "t"],
            on_cycle("1 (A)", ended),
        ),
        (
            "B id:b\nP\nA id:a dep:b\nC id:a",
            &[archive, "j", "j", "V", "x"],
            "blocked by 1 (B) — <Esc>, then :id 3 gives one a new id"
                .to_owned(),
        ),
        (
            "B id:b\nA id:a dep:b\nP\nC id:a",
            &[archive, "j", "V", "j", "x"],
            "blocked by 1 (B) — <Esc>, then :id 2 gives one a new id"
                .to_owned(),
        ),
        (
            "B\nA id:a\nC id:a",
            &[archive, "j", "V", "x"],
            "also on 3 — <Esc>, then :id 2 gives one a new id".to_owned(),
        ),
        // the `<Esc>` of the detail panel comes before that of VISUAL
        (
            list,
            &["j", "V", "<Esc>", "zi", "<C-w>2", "gv", "t"],
            on_cycle("1 (A)", " — <Esc><Esc>, then :id 1 gives one a new id"),
        ),
        // over an archived line too
        (
            "B id:w\nC id:a\nA id:a dep:w",
            &[archive, ":set hidden_tasks=<CR>", "j", "j", "V", "G", "x"],
            "blocked by 1 (B) — <Esc>, then :id 3 gives one a new id"
                .to_owned(),
        ),
    ]);
}

/// The step to a task the Later switch hides.
const SWITCH: &str = ", not shown — the Later switch in [5] Filters shows it";

/// A list, the keys pressed on it and what the screen then says.
type Said<'a> = (&'a str, &'a [&'a str], String);

/// Presses the keys of each row, checked, and reads what the screen says.
fn each_says(rows: &[Said<'_>]) {
    for (todo, pressed, says) in rows {
        let mut side = Side::new(todo.as_bytes(), 0);
        side.model.update(Msg::Resize(150, 16));
        for key in *pressed {
            side.checked(key, &[]);
        }
        let shown = screen(&side.model, 150, 16).join("\n");
        assert!(shown.contains(says), "{todo}: {pressed:?}: {shown}");
    }
}

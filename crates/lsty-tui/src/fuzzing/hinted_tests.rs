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

/// A done task a command refuses or passes over is reopened first; one
/// whose id another line of done.txt keeps is given a new one, one a reopen
/// would empty is deleted. Over a selection a `:reopen` is of all of it, so
/// one of a single task is not said. The gate says each `:reopen` as `:id`
/// and each `:id` as `:reopen` too, which the check refuses.
pub(super) fn a_done_task_is_taken_back_by_the_step_that_works() {
    let done = "x 2026-09-01 A id:t\nx 2026-09-02 B id:t\n\
                x 2026-09-03 C id:c\nx 2026-09-03 wontdo:true\n\
                x 2026-09-04 D id:w wontdo:true\n\
                x 2026-09-05 E id:w wontdo:true";
    let all = ":set hidden_tasks=<CR>";
    let due = ":due 2027-01-01<CR>";
    let refused = |says: &str| format!("is archived{says}");
    // the `:` line of a refusal is still open
    let first = |call: &str| refused(&format!(" — use <Esc>{call} first"));
    let passed = |says: &str| format!("is already won't do; use {says}");
    // `lead` holds the form of its numbers
    let emptied = "1, 2 have nothing to reopen — :del 1".to_owned();
    each_says(&[("x pri:A\nx pri:B\nG", &["2x"], emptied)]);
    each_says_over(
        done,
        &[
            ("G", &[all, ":dep 2 on 1<CR>"], first(", then :id 2")),
            ("G", &[all, ":dep 4 on 1<CR>"], first(", then :reopen 4")),
            ("G", &[all, "j", "V", "j", due], first("gv, then :reopen")),
            ("G", &[all, "2j", "V", "j", due], first(", then :id 3")),
            ("G", &[all, "3j", "V", "j", due], refused("\n")),
            (
                "G",
                &[all, "4j", "V", "j", due],
                refused(" — use <Esc>, then :del 5"),
            ),
            ("G", &[all, ":do 5<CR>"], passed(":del 5")),
            ("G", &[all, ":do 6<CR>"], passed(":id 6 first")),
        ],
    );
    // a record of another day, and the half of a line that goes too, stay
    // in done.txt beside a reopen; another task with the id does not
    let half = "G\nx 2026-09-01 A id:t";
    each_says_over(
        "x 2026-09-01 A id:t\nx 2026-09-02 A id:t",
        &[
            (half, &[all, ":dep 3 on 1<CR>"], first(", then :reopen 3")),
            (half, &[all, ":dep 4 on 1<CR>"], first(", then :id 4")),
        ],
    );
    each_says_over(
        "x 2026-09-01 B id:t\nx 2026-09-01 A id:t",
        &[(half, &[all, "j", "V", "j", due], first("gv, then :reopen"))],
    );
    // the write archives a task beside it with its id
    each_says_over(
        "x 2026-09-02 C id:t wontdo:true",
        &[(
            "G id:t",
            &[":set auto_archive<CR>", all, ":do 1,2<CR>"],
            passed(":id 1 first"),
        )],
    );
}

/// A task a reopen would put on a loop has the loop opened first, by a link
/// the todo file holds: over a selection too, which that step is not of. It
/// has no step where the todo file holds none.
pub(super) fn a_closed_task_is_kept_off_a_loop() {
    let pair = "P id:p dep:t\nx 2026-09-01 T id:t dep:p\nK";
    let open = "P id:p dep:t";
    let all = ":set hidden_tasks=<CR>";
    let each = ":pri A<CR>";
    let pri = |n: &str| format!(":pri {n} A<CR>");
    let done = |says: &str| format!("is done{says}");
    let archived = |says: &str| format!("is archived{says}");
    let cut = " — use <Esc>, then :undep 2 on 1 first";
    let shut = "x 2026-09-01 T id:t dep:p";
    let kept = " — use <Esc>, then :undep 1 on 2 first";
    each_says(&[
        (pair, &[all, &pri("2")], done(cut)),
        (pair, &[all, "j", "V", each], done(cut)),
        (pair, &[all, "V", "G", each], done(cut)),
        (
            "P id:p dep:t\nx 2026-09-01 T id:t dep:p wontdo:true",
            &[all, ":do 2<CR>"],
            "2 is already won't do; use :undep 2 on 1 first".to_owned(),
        ),
        (
            "A id:a\nx 2026-09-01 T id:t dep:u\nx 2026-09-01 U id:u dep:t",
            &[all, "j", "V", "j", each],
            done("\n"),
        ),
        // the task that waits needs a new id before it can be named
        (
            "P id:p dep:t\nx 2026-09-01 T id:t dep:p\nQ id:p",
            &[all, &pri("2")],
            done(" — <Esc>, then :id 1 gives one a new id"),
        ),
    ]);
    each_says_over(
        shut,
        &[
            (open, &[all, &pri("2")], archived(kept)),
            (open, &[all, "j", "V", each], archived(kept)),
        ],
    );
    each_says_over(
        "x 2026-09-01 S id:s dep:s",
        &[("G", &[all, &pri("2")], archived("\n"))],
    );
    // two records of one id beside a copy are proven to be on none for each
    // alone, not together
    let new_id = " — use <Esc>, then :id 4 first";
    let twice = "x 2026-09-01 T id:t\nx 2026-09-02 T id:t";
    let copy = "P dep:q\nQ id:q\nx 2026-09-03 T id:t";
    each_says_over(
        twice,
        &[(copy, &[all, "G", "k", "V", "G", each], archived(new_id))],
    );
}

/// The step back from a task passed over names the rows of the list the key
/// left, one above it added or gone, and works as it is said; after a new
/// task refused, those of the list once the keys before it close its field.
pub(super) fn a_step_back_is_of_the_list_the_key_left() {
    let all = ":set hidden_tasks=<CR>";
    let beside = "P id:p dep:b\nx 2026-09-01 B id:b dep:p wontdo:true";
    let next = &format!("R due:2026-09-30 rec:1d\n{beside}");
    let gone = &format!("R\n{beside}");
    let put = ":set auto_archive<CR>";
    let passed = |says: &str| format!("is already won't do; use :{says}");
    let apart = "no longer waits for";
    each_says(&[
        (next, &[all, ":do 1,3<CR>"], passed("undep 4 on 3 first")),
        (
            next,
            &[all, ":do 1,3<CR>", ":undep 4 on 3<CR>"],
            format!("4 {apart} 3"),
        ),
        (
            gone,
            &[put, all, ":do 1,3<CR>"],
            passed("undep 2 on 1 first"),
        ),
        (
            gone,
            &[put, all, ":do 1,3<CR>", ":undep 2 on 1<CR>"],
            format!("2 {apart} 1"),
        ),
        (
            "A id:k\nC\nB id:k",
            &["O", "Z dep:k", "<CR>"],
            " — <C-g>, then :id 1 gives one a new id".to_owned(),
        ),
        (
            "A id:a dep:w\nB id:w dep:a",
            &["gO", "Z", "<CR>"],
            "2 → 3 → 2 is a dependency cycle — use <C-g>, then :undep 1 on 2 \
             first"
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
    each_says_over("", rows);
}

/// [`each_says`] with the done file `done`, the usual one when empty.
fn each_says_over(done: &str, rows: &[Said<'_>]) {
    for (todo, pressed, says) in rows {
        let mut side = Side::new(todo.as_bytes(), 0);
        side.model.update(Msg::Resize(150, 16));
        if !done.is_empty() {
            std::fs::write(side.dir.path().join("done.txt"), done).unwrap();
            drop(crate::test_util::reload(&mut side.model));
        }
        for key in *pressed {
            press(&mut side, key);
        }
        let shown = screen(&side.model, 150, 16).join("\n");
        assert!(shown.contains(says), "{todo}: {pressed:?}: {shown}");
        side.lead(&[shown]);
    }
}

/// Presses `key`, or runs a whole `:` line on the rows selected or those
/// it names.
fn press(side: &mut Side, key: &str) {
    let typed = key.strip_prefix(':');
    let Some(text) = typed.and_then(|text| text.strip_suffix("<CR>")) else {
        return side.checked(key, &[]);
    };
    side.checked(":", &[]);
    let selected = side.ranged().is_some();
    keys(&mut side.model, text);
    let (model, rows) = (&side.model, shown(&side.model));
    let row = |n: &str| rows.get(&n.parse().ok()?).copied();
    side.opened = if selected {
        let rows = model.rows_of(0);
        rows.iter()
            .map(|r| crate::fuzzing::line(r.place()))
            .collect()
    } else {
        text.split([' ', ',']).filter_map(row).collect()
    };
    side.checked("<CR>", &[]);
}

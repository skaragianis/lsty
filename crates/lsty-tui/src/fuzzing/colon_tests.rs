//! The checks of the `:` steps of the `hints` property.

use lsty_core::errs::Fixed;

use super::of_row;
use crate::fuzzing::{
    Files, Rows, names,
    said::typed::{fixed, read},
};

/// A `:` line over the selection counts as `do` when its first word runs
/// it: by its name or an alias, in any case; a word that runs no one
/// command names none.
#[test]
fn a_colon_line_names_the_command_its_first_word_runs() {
    let rows = [
        ("do", Some("do")),
        (" DONE 2", Some("do")),
        ("rm", Some("del")),
        ("del ", Some("del")),
        ("d", None),
        ("", None),
    ];
    for (typed, want) in rows {
        assert_eq!(names(typed).as_deref(), want, "{typed:?}");
    }
}

/// The refusal of a `:del` that would leave a task empty is of the row
/// typed when it names that task or one that waits for it, no other; any
/// other clause only when it names that task.
#[test]
fn a_colon_delete_is_refused_for_a_task_that_waits_for_its_row() {
    let files: Files = [b"A id:b\ndep:b\nC".to_vec(), Vec::new()];
    let rows: Rows = (1..=3).map(|n| (n, (0, n - 1))).collect();
    for (said, want) in [
        (fixed(1, Fixed::WouldBeEmpty), true),
        (fixed(2, Fixed::WouldBeEmpty), true),
        (fixed(3, Fixed::WouldBeEmpty), false),
        (fixed(1, Fixed::Deleted), true),
        (fixed(2, Fixed::Deleted), false),
    ] {
        let c = read([said.clone()]).clauses.swap_remove(0);
        let held = of_row(c, (&rows, &files), ((0, 0), 1), "");
        assert_eq!(held, want, "{said:?}");
    }
}

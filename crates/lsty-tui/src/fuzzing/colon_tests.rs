//! The checks of the `:` steps of the `hints` property.

use crate::fuzzing::names;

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

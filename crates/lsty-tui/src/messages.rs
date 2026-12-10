//! The texts the writes of the list show, besides those of the
//! operations.

use lsty_core::{errs, ops, todotxt::Line};

/// How the message in the status line is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tone {
    /// What happened.
    #[default]
    Notice,
    /// A warning, or a refusal that is no error: it comes first on the status
    /// line.
    Warning,
    /// An error: nothing was done.
    Alert,
}

/// What the status line says when the task of a line being edited is gone.
pub(crate) const GONE: &str = "the task is gone";

/// What a field says when a commit on a line that changed is refused.
pub(crate) const REFUSED: &str =
    "the list changed — look again; <Esc> drops your edit";

/// The same, when what refuses is a `dep:` in the text.
pub(crate) const DEP_REFUSED: &str =
    "the list changed — <Esc> drops it, or delete the dep:";

/// The message of a query's error `e`, followed by its hint when it has one,
/// worded as the TUI does. No model shows the list yet, so a hint that
/// named a task would name it by the wrong number: it names none.
pub(crate) fn hinted(e: &errs::Error) -> String {
    e.hint_said().map_or_else(
        || e.message().to_owned(),
        |hint| {
            let hint = hint.render(
                |name| {
                    debug_assert!(false, "a query hint names a task");
                    name.cli()
                },
                ":",
                false,
            );
            format!("{} — {}", e.message(), errs::lossy(&hint))
        },
    )
}

/// What the status line says when the lock is held by someone else.
pub(crate) fn busy(name: &str) -> String {
    format!(
        "{name} is busy (locked by another writer) \
         — nothing changed, try again"
    )
}

/// The refusal of `gD` over tasks that are all due today or done.
pub(crate) const ALREADY_DUE_TODAY: &str = "already due today or done";

/// The refusal of `t` over todo and done tasks.
pub(crate) const SOME_DONE: &str = "some are done — nothing changed";

/// The refusal of a press over several tasks of which some are archived.
pub(crate) const SOME_ARCHIVED: &str = "some are archived — nothing changed";

/// How a message names a task: its text, or its line as written when
/// it has no text, only tags.
pub(crate) fn name_of(line: &Line) -> String {
    let text = errs::lossy(&line.text());
    if text.is_empty() {
        errs::lossy(line.raw())
    } else {
        text
    }
}

/// The refusal of the one archived task named `name`.
pub(crate) fn archived_task(name: &str) -> String {
    format!("{name}{ARCHIVED_TASK}")
}

/// The words after the task [`archived_task`] names.
pub(crate) const ARCHIVED_TASK: &str = " is archived — x reopens it";

/// The refusal of `t`, `T`, `<C-a>` and `<C-x>` on the one done task named
/// `name`, won't do or not.
pub(crate) fn closed_task(name: &str) -> String {
    format!("{name}{CLOSED_TASK}")
}

/// The words after the task [`closed_task`] names.
pub(crate) const CLOSED_TASK: &str = " is done — x reopens it";

/// The refusal of `x` or `dd` over done tasks, at `places`, that reopening
/// would leave empty: `alone` when the press covers no other task, else
/// `dd` takes them only on their own.
pub(crate) fn emptied(places: &[String], alone: bool) -> String {
    let (has, step) = match (places, alone) {
        ([_], true) => ("has", "it"),
        ([_], false) => ("has", "it on its own"),
        (_, true) => ("have", "them"),
        (_, false) => ("have", "each on its own"),
    };
    let places = places.join(", ");
    format!("{places} {has} nothing to reopen \u{2014} dd deletes {step}")
}

pub(crate) const CLOSED_TASKS: &str = "all are done — x reopens them";

/// What a second `t` says when it puts back what the first one stopped.
pub(crate) const PUT_BACK: &str = "put back as it was";

/// The refusal of a new task that waits for the archived task named
/// `name`, which has no id.
pub(crate) fn archived_no_id(name: &str) -> String {
    format!("{name}{ARCHIVED_NO_ID}")
}

/// The words after the task [`archived_no_id`] names.
pub(crate) const ARCHIVED_NO_ID: &str =
    " is archived and has no id — x reopens it first";

/// What the status line says after the human's own action made a task
/// stop matching the view.
pub(crate) const STICKY: &str = "hides at the next key or in 2 seconds";

/// What the status line says about a task without links.
pub(crate) const NO_LINK: &str = "no link on this task";

/// What the status line says with no yank and nothing in the clipboard.
pub(crate) const NO_PASTE: &str = "nothing to paste";

/// The refusal of `gv` with no selection ever made.
pub(crate) const NO_LAST_VISUAL: &str = "no selection to select again";

/// The refusal of `gv` when a task of the last selection is not shown.
pub(crate) const VISUAL_NOT_SHOWN: &str = "the selection is not shown";

/// The refusal of `<C-o>` with no earlier jump left to go back to.
pub(crate) const NO_JUMP_BACK: &str = "no earlier jump";

/// The refusal of `u` with no step to undo.
pub(crate) const NO_UNDO: &str = "nothing to undo";

/// The refusal of `<C-r>` with no step to redo.
pub(crate) const NO_REDO: &str = "nothing to redo";

/// The refusal of `gc` with no filter text to clear.
pub(crate) const NO_FILTERS: &str = "no filters to clear";

/// What `gc` says when it cleared the filters.
pub(crate) const FILTERS_CLEARED: &str = "filters cleared";

/// What the status line adds when the clipboard could not be read and
/// the last yank was pasted.
pub(crate) const UNREADABLE: &str =
    "clipboard not readable \u{2014} pasted the last yank";

/// What the status line says after a yank of `n` tasks.
pub(crate) fn yanked(n: usize) -> String {
    format!("yanked {}", ops::counted(n, "task"))
}

/// The words the refusal to move a task in a view that is not in file
/// order starts with, before the field.
pub(crate) const SORTED_BY: &str = "sorted by ";

/// The refusal to move a task in a view that is not in file order.
pub(crate) fn sorted(field: &str) -> String {
    format!("{SORTED_BY}{field} — press s for manual order")
}

/// The words the status line says before the path or link it opened.
pub(crate) const OPENED: &str = "opened ";

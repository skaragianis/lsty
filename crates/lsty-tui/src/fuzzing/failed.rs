//! What a failed check says after its message: the list it left.

use std::{
    cell::Cell,
    panic::{catch_unwind, resume_unwind, set_hook, take_hook},
    sync::Once,
};

use lsty_core::errs::lossy;

use super::{Files, Side, files_read, line, line_at};

/// Runs the check over `data`, the files before each key kept by none;
/// when it fails, runs it again, quiet, keeping them, so that the replay
/// says the list it left ([`Side::dump`]), and goes on with the first panic.
#[expect(clippy::print_stderr, reason = "a failed check says the list")]
pub(super) fn said(data: &[u8]) {
    let Err(panic) = super::hints_run(data, false) else {
        return;
    };
    let again = quietly(|| catch_unwind(|| super::hints_run(data, true)));
    match again {
        Ok(Ok(())) => eprintln!("the replay held"),
        Err(_) => eprintln!("the dump failed"),
        Ok(Err(_)) => {}
    }
    resume_unwind(panic);
}

thread_local! {
    /// Whether this thread's panics are said: the checks that catch one
    /// ([`quietly`]) leave it unsaid.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the panics of this thread unsaid. The hook is the process's,
/// so it is set once, and says what it replaced for the threads that are not
/// quiet.
pub(super) fn quietly<R>(f: impl FnOnce() -> R) -> R {
    static HOOK: Once = Once::new();
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            QUIET.set(self.0);
        }
    }
    HOOK.call_once(|| {
        let said = take_hook();
        set_hook(Box::new(move |info| {
            if !QUIET.get() {
                said(info);
            }
        }));
    });
    let _restore = Restore(QUIET.replace(true));
    f()
}

impl Side {
    /// Keeps the files `before` a key, for a list that keeps them, and what
    /// a write behind the list did to the dependents of the clipboard.
    pub(super) fn keep_before(&mut self, before: &Files) {
        self.clip.behind(before);
        if let Some(kept) = &mut self.before_key {
            kept.clone_from(before);
        }
    }

    /// What a failed check says after its message, a line each: the keys,
    /// the files `before` the last key and now, the rows shown and the
    /// message.
    pub(super) fn dump(&self, trail: &[String], before: &Files) -> String {
        let m = &self.model;
        let (read, now) = (files_read(m), self.files());
        let rows: Vec<_> = (m.rows.iter().enumerate())
            .map(|(i, r)| {
                let at = line_at(&read, line(r.place())).unwrap_or_default();
                format!("{} {}", m.place(i), lossy(at))
            })
            .collect();
        let files = ["todo.txt", "done.txt"].into_iter().enumerate();
        let files = files.map(|(i, name)| {
            let (before, after) = (lossy(&before[i]), lossy(&now[i]));
            format!(
                "{name} before the last key:\n{before}\n{name} now:\n{after}\n"
            )
        });
        let said = m.message.text().unwrap_or_default();
        format!(
            "keys: {trail:?}\n{}rows: {rows:?}\nsaid: {said}",
            files.collect::<String>()
        )
    }
}

//! What a failed check says after its message: the list it left.

use std::panic::{catch_unwind, resume_unwind, set_hook, take_hook};

use super::{Files, Side, files_read, line, line_at};

/// Runs the check over `data`, the files before each key kept by none;
/// when it fails, runs it again, quiet, keeping them, so that the replay
/// says the list it left ([`Side::dump`]), and goes on with the first panic.
#[expect(clippy::print_stderr, reason = "a failed check says the list")]
pub(super) fn said(data: &[u8]) {
    let Err(panic) = super::hints_run(data, false) else {
        return;
    };
    let hook = take_hook();
    set_hook(Box::new(|_| {}));
    let again = catch_unwind(|| super::hints_run(data, true));
    set_hook(hook);
    match again {
        Ok(Ok(())) => eprintln!("the replay held"),
        Err(_) => eprintln!("the dump failed"),
        Ok(Err(_)) => {}
    }
    resume_unwind(panic);
}

impl Side {
    /// Keeps the files `before` a key, for a list that keeps them.
    pub(super) fn keep_before(&mut self, before: &Files) {
        if let Some(kept) = &mut self.before_key {
            kept.clone_from(before);
        }
    }

    /// What a failed check says after its message, a line each: the keys,
    /// the files `before` the last key and now, the rows shown and the
    /// message.
    pub(super) fn dump(&self, trail: &[String], before: &Files) -> String {
        let m = &self.model;
        let text = |f: &[u8]| String::from_utf8_lossy(f).into_owned();
        let (read, now) = (files_read(m), self.files());
        let rows: Vec<_> = (m.rows.iter().enumerate())
            .map(|(i, r)| {
                let at = line_at(&read, line(r.place())).unwrap_or_default();
                format!("{} {}", m.place(i), text(at))
            })
            .collect();
        let files = ["todo.txt", "done.txt"].into_iter().enumerate();
        let files = files.map(|(i, name)| {
            let (before, after) = (text(&before[i]), text(&now[i]));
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

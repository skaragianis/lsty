//! The message in the status line: what it says, its tone, and the count
//! that lets a timer clear only the message it was set for.

use std::{fmt::NumBuffer, io::Write as _};

use lsty_core::errs::{
    Before, Clause, Lsty, Msg, Name, Shown, lossy, render_all,
};

use crate::messages::Tone;

/// The status message: the messages it says, each task named as the list
/// shows it, and their text. Every write that puts up text that differs from
/// what was there counts it, so that the model starts a life timer without
/// comparing before and after.
#[derive(Default)]
pub(crate) struct Said {
    msgs: Vec<Msg>,
    /// Whether tasks were selected when it was put up: a command it names
    /// is aimed at them.
    selected: bool,
    text: Option<String>,
    /// How the message is drawn.
    pub(crate) tone: Tone,
    /// Whether it asks to look again, the list having changed under what
    /// was under way: set only with the words that say so, by `look_again`,
    /// and cleared by any other text.
    looks: bool,
    count: u64,
}

impl Said {
    pub(crate) fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The messages the text says, without its lead ([`Said::lead`]).
    pub(crate) fn said(&self) -> &[Msg] {
        &self.msgs
    }

    /// Whether tasks were selected when it was put up.
    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) const fn selected(&self) -> bool {
        self.selected
    }

    pub(crate) const fn looks(&self) -> bool {
        self.looks
    }

    /// The count of messages put up and cleared.
    pub(crate) const fn count(&self) -> u64 {
        self.count
    }

    /// Whether there is a message that was put up since the count was
    /// `count`.
    pub(crate) const fn is_new(&self, count: u64) -> bool {
        self.text.is_some() && self.count != count
    }

    /// Puts up `said`, aimed at the tasks `selected`; none when it says
    /// nothing.
    pub(crate) fn put(&mut self, said: Vec<Msg>, selected: bool) {
        let text = render_all(&said, shown, &Lsty::TUI, selected);
        let text = Some(owned(text)).filter(|t| !t.is_empty());
        if text.is_some() && text != self.text {
            self.count += 1;
        }
        if text != self.text {
            self.looks = false;
        }
        self.msgs = if text.is_some() { said } else { Vec::new() };
        self.selected = selected;
        self.text = text;
    }

    pub(crate) fn say(&mut self, said: impl Into<Msg>) {
        self.put(vec![said.into()], false);
    }

    /// Puts up `said`, which asks to look again.
    pub(crate) fn look_again(&mut self, said: impl Into<Msg>) {
        self.say(said);
        self.looks = true;
    }

    /// Puts `said` in the place of the message it names anew, which still
    /// asks to look again when it did.
    pub(crate) fn rename(&mut self, said: Vec<Msg>, selected: bool) {
        let looks = self.looks;
        self.put(said, selected);
        self.looks = looks;
    }

    /// Says `lead` first, before what is up, until other text is put up:
    /// of a write that stopped, which the write of the input settled. One
    /// given up comes after a warning or a refusal: it is too long to
    /// leave room for it at 80 columns. What the text says
    /// ([`Said::said`]) stays what was up.
    pub(crate) fn lead(&mut self, lead: Msg) {
        let said = std::mem::take(&mut self.msgs);
        let mut all = said.clone();
        let first = self.tone == Tone::Notice || lead.says_finish();
        all.insert(if first { 0 } else { all.len() }, lead);
        self.rename(all, self.selected);
        self.msgs = said;
    }

    /// Puts `new` in the place of the first `n` messages.
    pub(crate) fn reword(&mut self, n: usize, mut new: Vec<Msg>) {
        new.extend(self.msgs.drain(n.min(self.msgs.len())..));
        self.put(new, self.selected);
    }

    /// Adds `note` to the message, or shows it alone.
    pub(crate) fn add(&mut self, note: impl Into<Msg>) {
        let mut said = std::mem::take(&mut self.msgs);
        said.push(note.into());
        self.rename(said, self.selected);
    }

    /// Adds `note` to the text the input put up, which counted it.
    pub(crate) fn push(&mut self, note: impl Into<Msg>) {
        let note = [note.into()];
        let text = render_all(&note, shown, &Lsty::TUI, self.selected);
        let mut all = self.text.take().map_or_default(|up| up + "; ");
        all.push_str(&owned(text));
        self.text = Some(all);
        self.msgs.extend(note);
    }

    /// Puts `keys` before the command of each hint.
    pub(crate) fn key(&mut self, keys: Before) {
        let mut said = std::mem::take(&mut self.msgs);
        for clause in said.iter_mut().flat_map(Msg::clauses_mut) {
            if let Clause::Hint(before, _) = clause {
                *before = keys;
            }
        }
        self.rename(said, self.selected);
    }

    /// Clears the message and its tone.
    pub(crate) fn clear(&mut self) {
        self.count += 1;
        self.msgs.clear();
        self.text = None;
        self.tone = Tone::Notice;
        self.looks = false;
    }
}

/// `text` as [`lossy`] gives it, not copied when it is whole.
fn owned(text: Vec<u8>) -> String {
    String::from_utf8(text).unwrap_or_else(|e| lossy(e.as_bytes()))
}

/// How the status line names a task: as the list shows it, once the
/// message is placed, else as the command line does.
pub(crate) fn shown(name: &Name, out: &mut Vec<u8>) {
    match &name.shown {
        Some(Shown::Row(row)) => {
            let mut digits = NumBuffer::new();
            out.extend_from_slice(row.format_into(&mut digits).as_bytes());
        }
        // a write to memory does not fail
        Some(shown) => drop(write!(out, "{shown}")),
        None => name.cli(out),
    }
}

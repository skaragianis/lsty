//! A refusal of a twin, read against the rows the list shows after the key.

use lsty_core::{config::Hidden, dates::Date, todotxt::Line};

use super::{
    Press, Rows, has_id, id_at, in_todo, line_at, line_named, line_of,
    said::{Kind, Left, Name, Twins},
};
use crate::{rows::Shows, sidebar::TOGGLES};

/// Reads each refusal of a twin the press said, against the `rows`, the
/// files of the press and the switches `shows` after it.
pub(super) fn held(press: &Press<'_>, rows: &Rows, shows: Shows) {
    for c in &press.said.clauses {
        let Kind::Twins(twins) = &c.kind else {
            continue;
        };
        let Some(Name::Id(id)) = &c.name else {
            panic!("a twin named by no id: {}", press.name);
        };
        Refusal {
            press,
            id,
            rows,
            shows,
        }
        .read(twins);
    }
}

/// A twin refusal of the task `id`, which the press acted on `press.seen`.
struct Refusal<'a> {
    press: &'a Press<'a>,
    id: &'a str,
    rows: &'a Rows,
    shows: Shows,
}

impl Refusal<'_> {
    /// The refusal must name every other line of the id, each once and by
    /// the row it has now or else by its line; or, when none is a row, the
    /// switch that hides the first of them, or `gc` when none does; a bare
    /// one counts the lines of its file, or of the first file that has more
    /// than one, todo.txt first, as a lookup by the id finds them. The `:id`
    /// step must name a line of the id.
    fn read(&self, twins: &Twins) {
        match &twins.left {
            Left::Named(names) => self.named(twins.lines, names),
            Left::Hidden(switch) => self.hidden(twins.lines, *switch),
            Left::Bare(file) => self.bare(twins.lines, *file),
        }
        let at = twins.step.as_ref().map(|s| line_of(s, self.rows));
        let name = self.press.name;
        assert!(
            at.is_none_or(|at| at.is_some_and(|at| self.holds(at))),
            "{name}"
        );
    }

    fn holds(&self, at: (usize, usize)) -> bool {
        id_at(self.press.files[1], at).as_deref() == Some(self.id)
    }

    fn bare(&self, lines: usize, file: Option<usize>) {
        let files = self.press.files[1];
        let on = |f: usize| {
            let lines = files[f].split(|b| *b == b'\n');
            lines.filter(|l| has_id(l, self.id)).count()
        };
        let n = file.map_or_else(
            || [on(0), on(1)].into_iter().find(|n| *n > 1).unwrap_or(0),
            on,
        );
        assert!(n == lines, "{n}, not {lines} lines: {}", self.press.name);
    }

    fn named(&self, lines: usize, names: &[Name]) {
        let name = self.press.name;
        let at: Vec<_> = (names.iter())
            .map(|n| line_named(n, self.rows, self.press.files[1], name))
            .collect();
        assert!(at.len() + 1 == lines, "{lines} lines: {names:?}: {name}");
        let mut once = at.clone();
        once.sort_unstable();
        once.dedup();
        assert!(
            once.len() == at.len(),
            "{names:?} names a line twice: {name}"
        );
        assert!(at.iter().all(|&at| self.holds(at)), "{names:?}: {name}");
        assert!(
            (self.press.seen.iter())
                .any(|s| self.holds(*s) && !at.contains(s)),
            "{names:?} names the line pressed, or no line was: {name}"
        );
    }

    /// The lines of todo.txt that hold the id are `lines` and none is a
    /// row; `switch` is the first switch that is off and hides the first of
    /// them, `gc` when none is.
    fn hidden(&self, lines: usize, switch: Option<Hidden>) {
        let name = self.press.name;
        let twins: Vec<_> = (self.press.files[1][0].split(|b| *b == b'\n'))
            .enumerate()
            .filter(|(_, l)| has_id(l, self.id))
            .collect();
        assert!(twins.len() == lines, "{lines} lines: {name}");
        let row = |at| self.rows.values().any(|r| *r == (0, at));
        assert!(!twins.iter().any(|(at, _)| row(*at)), "shown: {name}");
        let first = Line::parse(twins[0].1);
        let hides = |w: &Hidden| !self.shows.on(*w) && self.hides(*w, &first);
        let hiding = TOGGLES.iter().map(|(w, _)| *w).find(hides);
        assert_eq!(hiding, switch, "{name}");
    }

    /// Whether the switch `what` hides `line` of todo.txt: a task started
    /// and not done is shown whatever the Later and Blocked switches say,
    /// and a `dep:` waits on the first line of its id.
    fn hides(&self, what: Hidden, line: &Line) -> bool {
        let tags = line.tags();
        let doing = !line.is_done() && tags.underway;
        let open = |dep: &[u8]| {
            let at =
                in_todo(self.press.files[1], &String::from_utf8_lossy(dep));
            let line = at.and_then(|at| line_at(self.press.files[1], at));
            line.is_some_and(|l| !Line::parse(l).is_done())
        };
        let later = tags.threshold.and_then(Date::parse);
        match what {
            Hidden::Archive => false,
            Hidden::Done => line.is_done(),
            Hidden::Later => {
                !doing && later.is_some_and(|t| t > self.press.today)
            }
            Hidden::Blocked => {
                !doing && !line.is_done() && tags.deps.iter().any(|d| open(d))
            }
        }
    }
}

#[cfg(test)]
#[path = "twins_tests.rs"]
mod tests;

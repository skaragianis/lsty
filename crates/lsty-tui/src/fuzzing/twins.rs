//! A refusal of a twin, read against the rows the list shows after the key.

use lsty_core::{config::Hidden, dates::Date, todotxt::Line};

use super::{
    Press, Rows, has_id, id_at, in_todo, line_at, line_named,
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

/// The line the `:id` step of a refusal names, if it has one.
type Step = Option<(usize, usize)>;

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
    /// step must name a line whose new id clears the refusal: for one that
    /// names the other lines, a line pressed that it does not name, every
    /// line of its file that holds the id and was not pressed being named;
    /// for a bare one, the first line it counts. Which pressed lines a key
    /// moves is not known here, so a pressed twin a key leaves in place is
    /// checked by the key itself (`colon::link` for `:dep`).
    fn read(&self, twins: &Twins) {
        let (rows, files, name) =
            (self.rows, self.press.files[1], self.press.name);
        let at = twins
            .step
            .as_ref()
            .map(|s| line_named(s, rows, files, name));
        match &twins.left {
            Left::Named(names) => self.named(twins.lines, names, at),
            Left::Hidden(switch) => self.hidden(twins.lines, *switch),
            Left::Bare(file) => self.bare(twins.lines, *file, at),
        }
    }

    fn holds(&self, at: (usize, usize)) -> bool {
        id_at(self.press.files[1], at).as_deref() == Some(self.id)
    }

    /// The lines of file `f` after the press that hold the id.
    fn on(&self, f: usize) -> Vec<(usize, usize)> {
        let lines = self.press.files[1][f].split(|b| *b == b'\n').enumerate();
        let held = lines.filter(|(_, l)| has_id(l, self.id));
        held.map(|(at, _)| (f, at)).collect()
    }

    fn bare(&self, lines: usize, file: Option<usize>, step: Step) {
        let held = file.map_or_else(
            || [self.on(0), self.on(1)].into_iter().find(|h| h.len() > 1),
            |f| Some(self.on(f)),
        );
        let held = held.unwrap_or_default();
        let (n, name) = (held.len(), self.press.name);
        assert!(n == lines, "{n}, not {lines} lines: {name}");
        let first = held.first().copied();
        assert!(step.is_none_or(|at| Some(at) == first), "{name}");
    }

    fn named(&self, lines: usize, names: &[Name], step: Step) {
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
        let seen = &self.press.seen;
        let pressed = |s: &&(usize, usize)| self.holds(**s) && !at.contains(s);
        let pressed: Vec<_> = seen.iter().filter(pressed).collect();
        assert!(
            !pressed.is_empty(),
            "{names:?} leaves no line pressed: {name}"
        );
        assert!(step.is_none_or(|s| pressed.contains(&&s)), "{name}");
        let told = |l: &(usize, usize)| seen.contains(l) || at.contains(l);
        let mut file = pressed.iter().flat_map(|(f, _)| self.on(*f));
        assert!(file.all(|l| told(&l)), "{names:?} leaves a twin: {name}");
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

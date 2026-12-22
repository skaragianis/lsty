//! A refusal of a twin, read against the rows the list shows after the key.

use lsty_core::{
    config::Hidden,
    dates::Date,
    errs::{Id, Show},
    todotxt::Line,
};

use super::{
    At, Files, Message, Press, Rows, Spot,
    claims::passed_over,
    has_id, id_at, in_todo, line_at,
    pressed::line_named,
    said::{By, Kind, Left, Name, Twins},
};
use crate::{rows::Shows, sidebar::TOGGLES};

/// Reads each refusal of a twin the press said, against the `rows`, the
/// files of the press and the switches `shows` after it.
pub(super) fn held(press: &Press<'_>, rows: &Rows, shows: Shows) {
    let (files, name) = (press.files[1], press.name);
    let id_of = |n| {
        let (files, at) = press.spot(n, At::After, rows);
        id_at(files, at)
    };
    let mut told = Vec::new();
    for c in &press.said.clauses {
        if press.history() && matches!(c.kind, Kind::Twins(_)) {
            assert!(
                !told.contains(&(&c.name, &c.kind)),
                "{c:?} again: {name}"
            );
            told.push((&c.name, &c.kind));
        }
        match (&c.name, &c.kind) {
            (_, Kind::NowOn(id, names)) => {
                // each line its hint names holds the id
                assert!(
                    !names.is_empty()
                        && names.iter().all(|n| id_of(n).as_ref() == Some(id)),
                    "{name}"
                );
            }
            (_, Kind::Renew(n)) => {
                // the line it names holds an id lsty may not write: a twin's
                // hint is the twin's own
                assert!(
                    id_of(n).is_some_and(|id| Id::new(id).is_none()),
                    "{name}"
                );
            }
            (Some(Name::Id(id)), Kind::InBoth) => {
                let held = |f: &Vec<u8>| {
                    f.split(|b| *b == b'\n').any(|l| has_id(l, id))
                };
                assert!(files.iter().all(held), "not in both: {id}: {name}");
            }
            (Some(Name::Id(id)), Kind::Twins(twins)) => {
                Refusal {
                    press,
                    id,
                    rows,
                    shows,
                }
                .read(twins);
            }
            (_, kind) => assert!(kind.by() != By::Twins, "{kind:?}: {name}"),
        }
    }
}

/// Reads each twin refusal `said` of a `:dep` of the line `waits` on the
/// line `on`, both as on disk after the key (none when another writer
/// changed it), against the `files` and `rows` after it. A refusal that
/// names the other lines of an id names `waits` when it holds that id, as a
/// new id for it clears nothing, and its `:id` step names `on`, whose new
/// id clears the refusal: a `:dep` moves nothing, so a copy of `on` in the
/// other file is no interrupted move to finish.
pub(super) fn dep_held(
    said: &Message,
    [waits, on]: [Option<(usize, usize)>; 2],
    (files, rows): (&Files, &Rows),
    name: &str,
) {
    for c in &said.clauses {
        let (Kind::Twins(twins), Some(Name::Id(id))) = (&c.kind, &c.name)
        else {
            continue;
        };
        let (Left::Named(names) | Left::Unshown(names, ..)) = &twins.left
        else {
            continue;
        };
        let at = |n| line_named(n, rows, files, name);
        let holds = |l| id_at(files, l).as_deref() == Some(id.as_str());
        let listed = |l| names.iter().any(|n| at(n) == l);
        assert!(waits.is_none_or(|w| !holds(w) || listed(w)), "{name}");
        let step = |o| twins.step.as_ref().is_none_or(|s| at(s) == o);
        assert!(on.is_none_or(step), "{name}");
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
    /// switch that hides the first of them, or `gc` when none does. A bare
    /// one counts the lines of its file, or of the first file that has more
    /// than one, todo.txt first, as a lookup by the id finds them; it acted
    /// on none of them, so it never says one is hidden while another is a
    /// row. The `:id` step must name a line whose new id clears the refusal:
    /// for one that names the other lines, a line pressed that it does not
    /// name and the command the key runs, if it runs one, does not pass over
    /// (a line a key moves is one it changes), every line of its file that
    /// holds the id and was not pressed being named, or, when every line
    /// named is in the file of a pressed line the command changes and that
    /// line has a copy with the id in the other file, which a move finishes,
    /// the first line named; for a bare one, the first line it counts that
    /// `:id` can take, a row or a line of done.txt. A `:` command runs none
    /// here, so a pressed twin it leaves in place is checked by the command
    /// itself (`dep_held` for `:dep`).
    fn read(&self, twins: &Twins) {
        let at = twins.step.as_ref().map(|s| self.line(s));
        match &twins.left {
            Left::Named(names) => self.named(twins.lines, names, at),
            Left::Hidden(show, other) => {
                assert!(!other, "acted on none: {}", self.press.name);
                self.hidden(twins.lines, show);
            }
            Left::Unshown(names, show, other) => {
                self.named(twins.lines, names, at);
                self.acted_hidden(show, *other);
            }
            Left::Bare(file) => self.bare(twins.lines, *file, at),
        }
    }

    /// The line the name `n` of the hint stands for, after the press.
    fn line(&self, n: &Name) -> Spot {
        self.press.spot(n, At::After, self.rows).1
    }

    /// Whether the command the key runs, if any, changes the line `at`.
    fn changes(&self, at: (usize, usize)) -> bool {
        let (press, today) = (self.press, self.press.today.to_string());
        let line =
            Line::parse(line_at(press.files[1], at).unwrap_or_default());
        press
            .runs
            .is_none_or(|c| !passed_over(c, &line, at.0 == 1, &today))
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
        let shown =
            |at: &&(usize, usize)| self.rows.values().any(|r| r == *at);
        let first = held.iter().find(|at| at.0 == 1 || shown(at)).copied();
        assert!(step.is_none_or(|at| Some(at) == first), "{name}");
    }

    fn named(&self, lines: usize, names: &[Name], step: Step) {
        let name = self.press.name;
        let at: Vec<_> = names.iter().map(|n| self.line(n)).collect();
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
        let home = |p: (usize, usize)| at.iter().all(|a| a.0 == p.0);
        let moved = |p| home(p) && self.changes(p) && self.copied(p);
        let copy = || pressed.iter().any(|&&p| moved(p));
        let first = |s| at.first() == Some(&s) && copy();
        let own = |s| pressed.contains(&&s) && self.changes(s);
        assert!(step.is_none_or(|s| own(s) || first(s)), "{name}");
        let told = |l: &(usize, usize)| seen.contains(l) || at.contains(l);
        let left = self.to_tell(step);
        assert!(left.iter().all(told), "{names:?} leaves a twin: {name}");
    }

    /// The lines of the id in the file the line acted on leaves; a twin
    /// pressed in the other is one the command passes over, except that a
    /// `:` command judges a done copy it passes over by todo.txt too, when
    /// it acted on a line of the id there.
    fn to_tell(&self, step: Step) -> Vec<Spot> {
        let mut held = self.on(self.acted(step).0);
        let todo = |s: &Spot| s.0 == 0 && self.holds(*s);
        if self.press.colon && self.press.seen.iter().any(todo) {
            held.extend(self.on(0));
        }
        held
    }

    /// Whether the other file holds a copy of the line `at`, with the id.
    fn copied(&self, (f, at): (usize, usize)) -> bool {
        let files = self.press.files[1];
        let line = line_at(files, (f, at)).map(Line::parse);
        let copy = |l| line_at(files, l).map(Line::parse);
        let mut other = self.on(1 - f).into_iter().filter_map(copy);
        other.any(|c| line.as_ref().is_some_and(|l| c.copy_of(l)))
    }

    /// The lines of todo.txt that hold the id are `lines`, and the hint
    /// is of the one the key acted on.
    fn hidden(&self, lines: usize, show: &Show) {
        let held = self.on(0);
        assert!(held.len() == lines, "{lines} lines: {}", self.press.name);
        self.acted_hidden(show, false);
    }

    /// The line the key acted on: the one the `step` names, else the first
    /// pressed of todo.txt that holds the id, else the first that does.
    fn acted(&self, step: Step) -> Spot {
        let pressed = (self.press.seen.iter())
            .find(|s| s.0 == 0 && self.holds(**s))
            .copied();
        step.or(pressed)
            .or_else(|| self.on(0).first().copied())
            .unwrap_or_else(|| panic!("no line: {}", self.press.name))
    }

    /// The line of todo.txt the key acted on is no row, and `show` has
    /// each switch that is off and hides it, `gc` when none does, after
    /// the `<Esc>` to the list; `other` says whether a row shows another twin.
    fn acted_hidden(&self, show: &Show, other: bool) {
        let name = self.press.name;
        assert_eq!(show.esc(), self.press.escapes, "{name}");
        let acted = self.acted(None);
        assert!(!self.rows.values().any(|r| *r == acted), "shown: {name}");
        let others = self.rows.values().any(|r| r.0 == 0 && self.holds(*r));
        assert_eq!(others, other, "{name}");
        let line = line_at(self.press.files[1], acted)
            .unwrap_or_else(|| panic!("no line {acted:?}: {name}"));
        assert_eq!(self.hiding(&Line::parse(line)), show.switches(), "{name}");
    }

    /// The switches that are off and hide `line` of todo.txt.
    fn hiding(&self, line: &Line) -> Vec<Hidden> {
        let hides = |w: &Hidden| !self.shows.on(*w) && self.hides(*w, line);
        TOGGLES.into_iter().filter(hides).collect()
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

//! The property the fuzz target `hints` checks: a run of keys over a list,
//! the files sometimes changed behind its back, against what the hint of
//! each key said the key would do.

use std::{
    cell::Cell, cmp::Ordering, collections::HashMap, fs, path::Path, rc::Rc,
};

use jiff::{SignedDuration, Timestamp};
use lsty_core::{
    config::{Config, Hidden},
    errs::{Nr, Source},
    keys::{Action, Matcher, Mode, Outcome, parse_keys},
    todotxt::{Line, TokenView},
};
use ratatui::layout::Position;
use tempfile::TempDir;

mod claims;

use claims::{
    CLAIMS, Claim, Held, NOW_YOURS, Reopen, Stopped, back_to, claim_cut,
};

pub use crate::field::fuzz::field_property;
use crate::{
    focus::Keys,
    hints::dim,
    history::Again,
    insert::Draft,
    messages::{STICKY, Tone},
    model::{Lost, Model},
    msg::{Gesture, Mouse, Msg},
    press::{Answer, opens_field, repeats_over, writes_line},
    rows::Row,
    test_util::{
        NOW, alone, deps, files, instant, keys, load_of, reload, screen,
        started, workdir,
    },
    track::Place,
};

/// The lines of a todo file; one may come more than once, as twins. A byte
/// picks one by its remainder of the length, which the type fixes: the
/// saved seeds depend on it, so an entry is never added or moved here.
const LINES: [&str; 12] = [
    "A",
    "(A) B +p @c",
    "(C) C due:2026-09-30",
    "x 2026-09-01 D",
    "x 2026-09-01 E wontdo:true",
    "F started:2026-09-29T0800Z",
    "G started:2026-09-29T0700Z owner:agent2",
    "Blocker id:b",
    "H dep:b",
    "I t:2099-01-01",
    "Read https://x.org/a",
    "",
];

/// The lines a list may hold besides `LINES` when the top three bits of the
/// first byte are `DEPENDENTS_TOP` (no seed has that top, so the others
/// keep their lists): a done prerequisite, a task that waits for it
/// and is claimed by an agent, or by the person, and a done task an agent
/// had started. A byte picks one by its remainder of the length, as for
/// `LINES`: the saved seeds depend on it, so an entry is never added or
/// moved here.
const DEPENDENTS: [&str; 4] = [
    "x 2026-09-01 P id:p",
    "Q dep:p started:2026-09-29T0700Z owner:agent2",
    "R dep:p started:2026-09-29T0800Z",
    "x 2026-09-01 S started:2026-09-29T0700Z owner:agent2",
];

/// The top three bits of the first byte that add `DEPENDENTS` to the lines.
const DEPENDENTS_TOP: u8 = 0b101;

/// The done file, shown when the config shows archived tasks.
const DONE: &str = "x 2026-09-01 Old\nx 2026-09-01 Kept id:o\n";

/// A done line that comes back still done: the done file ends with it, and
/// the done tasks are hidden, when the top three bits of the first byte are
/// `AGAIN_TOP` and the archived tasks are shown (no saved seed has both, so
/// the others keep their files).
const AGAIN: &str = "x 2026-09-01 x Again\n";

/// The top three bits of the first byte that, with the archived tasks
/// shown, add `AGAIN`.
const AGAIN_TOP: u8 = 0b100;

/// `stop` has no default key; `+` and `-` step the priority, as they did when
/// the seeds were found.
const BINDINGS: &str = "\
[normal]\nstop = [\"<F9>\"]\n\
cycle_priority = [\"gp\", \"+\"]\ncycle_priority_back = [\"gP\", \"-\"]\n\
[visual]\nstop = [\"<F9>\"]\n\
cycle_priority = [\"gp\", \"+\"]\ncycle_priority_back = [\"gP\", \"-\"]\n";

/// The keys pressed: a key, and what is typed after it. A step byte picks
/// one by its remainder of the length, which the type fixes: the saved
/// seeds depend on it, so an entry is never added or moved here. Another key
/// takes a byte of its own, as `DUE` and `UNOWN` do.
const KEYS: [(&str, &str); 38] = [
    ("x", ""),
    ("t", ""),
    ("T", ""),
    ("dd", ""),
    ("d", ""),
    ("<Del>", ""),
    ("-", ""),
    ("+", ""),
    ("gp", ""),
    ("<F9>", ""),
    (".", ""),
    ("u", ""),
    ("<C-r>", ""),
    ("J", ""),
    ("K", ""),
    ("yy", ""),
    ("y", ""),
    ("p", ""),
    ("P", ""),
    ("j", ""),
    ("k", ""),
    ("G", ""),
    ("gg", ""),
    ("v", ""),
    ("V", ""),
    ("<Esc>", ""),
    ("2", ""),
    ("3", ""),
    ("s", ""),
    ("gc", ""),
    ("/", "A<CR>"),
    ("/", "zzz<CR>"),
    ("<C-w>2", ""),
    ("<C-w>3", ""),
    ("<C-w>1", ""),
    ("gd", "2030-01-01<CR>"),
    ("gt", "k:v<CR>"),
    ("a", "Z<CR>"),
];

/// The keys pressed on a list whose file changed behind its back; fixed
/// like `KEYS`.
const STALE: [&str; 8] = ["x", "t", "T", "<Del>", "-", "+", "<F9>", "."];

/// A step byte at or above this changes the file behind the list's back;
/// with bit 3 the line it edits gets text that the search `A` matches.
const REWRITE: u8 = 0xF0;

/// The step byte that presses `gD`.
const DUE: u8 = 0xEE;

/// The step byte that removes the `owner:` tag of the task it acts on: the
/// person taking a claim that was an agent's, the start kept.
const UNOWN: u8 = 0xED;

/// A step byte in this range is a `:` command on one task, its low bits
/// picking the command (see `colon`). The range is none of the bytes the
/// seeds hold, so the seeds keep their keys.
const COLON: std::ops::RangeInclusive<u8> = 0xD1..=0xD6;

/// The step byte for the clock reaching a minute, whatever has the keys.
/// It and `DAY` are none of the bytes the other seeds hold.
const MINUTE: u8 = 0xB0;

/// The step byte for the clock a day later, and a turn of the wheel that
/// finds the day.
const DAY: u8 = 0xB1;

/// A step byte in this range is a rewrite as one at `REWRITE` is, but the
/// key pressed after it is an undo, or with bit 3 a redo, and no byte
/// follows but the line. The range is none of the bytes the seeds hold.
const AFTER: std::ops::RangeInclusive<u8> = 0xA0..=0xAF;

/// A list and the folder of its files.
struct Side {
    dir: TempDir,
    model: Model,
    /// Where each line of the file another writer changed went, while the
    /// list has not read it: none when it changed, went or got a twin. None
    /// once `behind` has checked the key, whether or not the list read.
    moved: Option<Vec<Vec<usize>>>,
    /// While the field a key opened is open, the lines that key was to
    /// write on.
    opened: Vec<(usize, usize)>,
    /// The list's clock.
    clock: Rc<Cell<Timestamp>>,
}

impl Side {
    /// A list of `todo` in the config the first byte `setup` picks (see
    /// [`hints_property`]).
    fn new(todo: &[u8], setup: u8) -> Self {
        let again = setup >> 5 == AGAIN_TOP && setup & 2 != 0;
        let config = Config {
            show_sidebar: setup & 1 != 0,
            show_detail: setup & 8 != 0,
            auto_archive: setup & 16 != 0,
            hidden_tasks: match (setup & 2 != 0, again) {
                (false, _) => alone().hidden_tasks,
                (true, false) => Vec::new(),
                (true, true) => vec![Hidden::Done],
            },
            ..alone()
        };
        let dir = workdir(todo);
        let done = [DONE, if again { AGAIN } else { "" }].concat();
        for (name, text) in [("keys.toml", BINDINGS), ("done.txt", &done)] {
            fs::write(dir.path().join(name), text)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        let mut deps = deps(dir.path(), config);
        let clock = Rc::new(Cell::new(instant(NOW)));
        let now = Rc::clone(&clock);
        deps.now = Box::new(move || now.get());
        let mut model = started(deps);
        let width = if setup & 4 == 0 { 60 } else { 120 };
        model.update(Msg::Resize(width, 24));
        let (moved, opened) = (None, Vec::new());
        Self {
            dir,
            model,
            moved,
            opened,
            clock,
        }
    }

    /// Lets the list read, as `read` does, and checks that no row is sticky
    /// after it but one that was, its task still out of the filter: a
    /// reading that is not the list's own write holds no row of its own.
    /// `kept` is where each line of the todo file went, for the task of an
    /// edited or twinned line; without it no line moves. A panel step still
    /// owed is the person's own and is settled first, as every reading
    /// settles it.
    fn reading(
        &mut self,
        kept: Option<&[Vec<usize>]>,
        read: impl FnOnce(&mut Model),
        trail: &[String],
    ) {
        self.model.flush_refilter();
        let held: Vec<Place> = (self.model.rows.iter())
            .filter(|r| r.sticky)
            .flat_map(|r| followed(r.place(), kept))
            .collect();
        read(&mut self.model);
        let m = &self.model;
        let scope = m.scope();
        for row in m.rows.iter().filter(|r| r.sticky) {
            assert!(
                held.contains(&row.place()),
                "sticky row {:?} was not sticky before the reading: {trail:?}",
                row.place()
            );
            let task = m.snap.task(row.id);
            assert!(
                task.is_some_and(|t| !scope.holds(&m.snap, t)),
                "sticky row {:?} is in the filter: {trail:?}",
                row.place()
            );
        }
    }

    /// Whether the list holds the todo file as it is on disk.
    fn read(&self) -> bool {
        self.model.snap.todo().to_bytes() == self.files()[0]
    }

    fn files(&self) -> [Vec<u8>; 2] {
        files(self.dir.path())
    }

    /// Presses `key` and checks it against its hint: a dim key changes
    /// nothing but its message (see [`Side::kept`]); a lit one that writes
    /// tasks either writes, or writes nothing and says why as an alert; and
    /// a key writes only on the lines the person saw (see [`Side::seen`]).
    /// A key its mode reads as two, one that acts or is dropped before its
    /// last stroke (`dd` in VISUAL: `d`, then a `d` of NORMAL), is checked
    /// as each in turn.
    fn checked(&mut self, key: &str, trail: &[String]) {
        let Some(at) = first_key(&self.model, key) else {
            return self.pressed(key, trail);
        };
        self.checked(&key[..at], trail);
        self.checked(&key[at..], trail);
    }

    /// Whether `action` writes: on its own (a field's `<CR>` among them),
    /// or as the `<CR>` of a prompt or `:` line aimed at lines.
    fn commits(&self, action: Action) -> bool {
        writes(&self.model, action)
            || action == Action::Execute && !self.opened.is_empty()
    }

    /// [`Side::checked`] of a key its mode reads as one.
    fn pressed(&mut self, key: &str, trail: &[String]) {
        let asked = asked(&self.model, key);
        let writes = asked.is_some_and(|(a, _)| self.commits(a));
        let aim = asked.map(|(a, _)| self.model.aimed(a));
        let history = matches!(aim, Some(Action::Undo | Action::Redo));
        let moves =
            matches!(aim, Some(Action::MoveTaskDown | Action::MoveTaskUp));
        let seen = self.seen(key);
        let sticky = self.model.rows.iter().any(|r| r.sticky);
        let before = self.kept();
        // The strokes before the last wait for it, and, like any key, let go
        // of the sticky tasks: a message names the rows left after them.
        let at = last_stroke(key).unwrap_or(0);
        keys(&mut self.model, &key[..at]);
        let was = shown(&self.model);
        keys(&mut self.model, &key[at..]);
        screen(&self.model, self.model.width, self.model.height);
        let m = &self.model;
        let name = format!(
            "{key} {asked:?} said {:?} after {trail:?}",
            m.message.text()
        );
        let wrote = self.files();
        let said = m.message.text();
        let way = aim.filter(|_| history);
        let press = Press {
            said,
            was: &was,
            seen: &seen,
            way,
            cut: aim == Some(Action::Delete),
            name: &name,
        };
        let written = self.named(&press, &before.0);
        let (now, said) = (shown(&self.model), said.unwrap_or_default());
        let lines = after(Some(said), "finished an interrupted move of ");
        let named = lines_of(&lines, &now, said);
        let finished = self.finished(&named, &before.0, &seen);
        let seen = [&seen, &finished[..]].concat();
        archived_as(&now, said, (&before.0, &wrote), &seen);
        assert!(
            history || kept_lines(&before.0, &wrote, &seen, &written, !moves),
            "wrote on lines not seen: {name}"
        );
        match asked {
            Some((_, answer)) if dim(answer) => {
                let mut kept = self.kept();
                // Like any key, a dim one lets go of the sticky tasks as the
                // timer would: the focus then leaves a panel that has
                // nothing to show for the list.
                let let_go = sticky && !m.rows.iter().any(|r| r.sticky);
                if let_go && kept.6 == Mode::Normal {
                    kept.6 = before.6;
                }
                assert_eq!(kept, before, "dim {name}");
            }
            Some(_) if writes && !self.typing() => {
                let alert = m.message.tone == Tone::Alert
                    && m.message.text().is_some();
                assert!(alert || wrote != before.0, "lit {name}");
            }
            _ => {}
        }
    }

    /// The lines on disk a lit `key` may write on, as a file and a line:
    /// those of the rows it acts on, followed to where another writer moved
    /// them when the list has not read its change; for `<CR>`, those of the
    /// key that opened the field. None once a reading changed the lines
    /// under the keys typed or the selection, but for a key that opens a
    /// field.
    fn seen(&self, key: &str) -> Vec<(usize, usize)> {
        if !self.opened.is_empty() {
            return self.opened.clone();
        }
        let m = &self.model;
        let Some((action, _)) = asked(m, key) else {
            return Vec::new();
        };
        let lost = m.lost != Lost::None && !opens_field(action);
        if lost || !writes_line(m.aimed(action)) {
            return Vec::new();
        }
        let again = m.again.as_ref().filter(|_| action == Action::Repeat);
        let typed = m.typed_count();
        let count = again.map_or(typed, |a| repeats_over(a, typed));
        let rows = m.rows_of(count).iter();
        rows.flat_map(|r| {
            let at = (usize::from(r.source == Source::Done), r.nr.index());
            self.follow(at)
        })
        .collect()
    }

    /// The lines of the done file that carry the `id:` of the `named` tasks
    /// of a move finished: the copy an interrupted move left there, which
    /// finishing it writes over. After, no more lines carry each id than the
    /// lines the key acted on (`seen`) did, or than carried it before.
    fn finished(
        &self,
        named: &[(usize, usize)],
        before: &Files,
        seen: &[(usize, usize)],
    ) -> Vec<(usize, usize)> {
        let files = self.files();
        let ids: Vec<String> = named
            .iter()
            .filter_map(|&(file, at)| {
                files[file].split(|b| *b == b'\n').nth(at)
            })
            .flat_map(|line| line.split(|b| *b == b' '))
            .filter(|w| w.starts_with(b"id:"))
            .map(|w| String::from_utf8_lossy(w).into_owned())
            .collect();
        let carries = |l: &[u8], id: &str| {
            l.split(|b| *b == b' ').any(|w| w == id.as_bytes())
        };
        let done = |files: &Files, id: &str| -> Vec<(usize, usize)> {
            let lines = files[1].split(|b| *b == b'\n').enumerate();
            lines
                .filter(|(_, l)| carries(l, id))
                .map(|(at, _)| (1, at))
                .collect()
        };
        let line = |(file, at): &(usize, usize)| {
            before[*file]
                .split(|b| *b == b'\n')
                .nth(*at)
                .unwrap_or_default()
        };
        let mut had = Vec::new();
        for id in &ids {
            let acted = seen.iter().filter(|at| carries(line(at), id)).count();
            let (twins, before) = (done(&self.files(), id), done(before, id));
            assert!(
                twins.len() <= acted.max(before.len()).max(1),
                "{named:?} left a twin of {id}: {twins:?}"
            );
            had.extend(before);
        }
        had
    }

    /// Where the line `at` (a file and a line) of the files the list shows
    /// stands on disk: where another writer moved it, none when it changed,
    /// went or got a twin, while the list has not read the change.
    fn follow(&self, at: (usize, usize)) -> Vec<(usize, usize)> {
        match (&self.moved, at) {
            (Some(moved), (0, line)) => {
                let to = moved.get(line).into_iter().flatten();
                to.map(|to| (0, *to)).collect()
            }
            _ => vec![at],
        }
    }

    /// The lines a message names after the write (a dependent unblocked or
    /// relinked, by its place now); a delete names a row of the list as it
    /// was before the key, one the key acted on, when no one changed the file
    /// behind the list. Every task it names by its place is checked by
    /// `history_named`, an undo or redo by what it repeats.
    fn named(&self, press: &Press<'_>, before: &Files) -> Vec<Written> {
        let (said, name) = (press.said.unwrap_or_default(), press.name);
        let body = press.way.and_then(|_| {
            let (head, body) = said.split_once(": ")?;
            ["undid", "redid"].contains(&head).then_some(body)
        });
        self.history_named(press, before, body.unwrap_or(said));
        let now = shown(&self.model);
        // A moved task is the same line at the row it moved to.
        let wrote = self.files();
        let line = |files: &Files, (file, at): (usize, usize)| {
            let mut lines = files[file].split(|b| *b == b'\n');
            lines.nth(at).map(<[u8]>::to_vec)
        };
        // A task no row shows is named by its line of the file as the key
        // read it: no row of the list, as another writer moved them, has it.
        let read: HashMap<_, _> = press
            .was
            .iter()
            .flat_map(|(n, at)| {
                self.follow(*at).into_iter().map(|at| (*n, at))
            })
            .collect();
        for (from, to) in moves(said) {
            let unshown = from.starts_with("line ");
            let rows = if unshown { &read } else { press.was };
            let from = lines_of(&[from], rows, name);
            let to = lines_of(&[to], &now, name)[0];
            // Another writer may have moved the line of a row, not one read.
            let walked = |at| if unshown { vec![at] } else { self.follow(at) };
            let moved = from.into_iter().flat_map(walked);
            let moved: Vec<_> = moved.map(|at| line(before, at)).collect();
            assert!(
                moved.is_empty() || moved.contains(&line(&wrote, to)),
                "moved to a row of another line: {name}"
            );
        }
        reopened_as(press, &now, &read);
        if body.is_some() {
            return Vec::new();
        }
        let mut earlier = deleted(Some(said));
        let places = named_places(said, false);
        let from = places.iter().filter(|p| p.2 == At::Before);
        earlier.extend(from.map(|p| p.0.to_string()));
        let gone = lines_of(&earlier, press.was, name);
        assert!(
            press.seen.is_empty()
                || gone.iter().all(|&at| self.acted(press.seen, at, false)),
            "named a row the key did not act on: {name}"
        );
        let dependents = ["unblocked ", "relinked "]
            .map(|word| lines_of(&after(Some(said), word), &now, name))
            .concat();
        // A dependent stopped, named by its place now, loses its claim.
        let all = dependents.into_iter().map(|at| (at, Same::Deps));
        let stopped = said.split("; ").filter_map(Stopped::of);
        let stopped = stopped.flat_map(|s| {
            let cut = Same::Cut(s.holder);
            let lines = lines_of(&[s.task], &now, name);
            lines.into_iter().map(move |at| (at, cut.clone()))
        });
        all.chain(stopped).collect()
    }

    /// Every task a message names by its place (see `named_places`) is a
    /// row, of the list shown now or of the one before the key, and, unless
    /// its clause says the task was already as asked or left alone (`changed
    /// since`), or a key that is no undo or redo wrote nothing, a line the
    /// write changed on disk. In such a clause of an ordinary press, other
    /// than `changed since`, the task is a row the key acted on, of the list
    /// before the key or, for a refusal, of the list it read and shows now.
    /// For a press of a file that changed behind the list, the tasks it
    /// unblocked or relinked are rows of the list it left, and the row a
    /// task moved or was reopened from is one of the list before the key.
    fn history_named(&self, press: &Press<'_>, before: &Files, body: &str) {
        let (now, after) = (shown(&self.model), self.files());
        let idle = press.way.is_none() && *before == after;
        assert!(
            *before != after
                || moves(body).is_empty()
                    && !MOVES.iter().any(|m| body.contains(m)),
            "moved, but wrote nothing: {}",
            press.name
        );
        self.claims_held(press, (before, &after), &now, body);
        let read = self.read();
        let undo = press.way == Some(Action::Undo);
        // `named` checks the line of a task that moved from a row to
        // another; one that stayed on its row changed like any other.
        let moved: Vec<String> = moves(body)
            .into_iter()
            .filter(|m| m.0 != m.1)
            .flat_map(|m| [m.0, m.1])
            .collect();
        for (n, said, at) in named_places(body, undo) {
            let lists = at.lists(&now, press.was);
            let rows: Vec<_> =
                lists.iter().filter_map(|r| r.get(&n)).collect();
            assert!(!rows.is_empty(), "no row {n}: {}", press.name);
            // A row of the list before is a line another writer may have
            // moved; one it changed cannot be followed.
            let changed = |row| {
                let lines = match at {
                    At::Before => self.follow(row),
                    At::After | At::Placed => vec![row],
                };
                lines.is_empty()
                    || lines.iter().any(|l| touched(before, &after, *l))
            };
            assert!(
                said != Said::Changed
                    || moved.contains(&n.to_string())
                    || idle
                    || rows.iter().any(|row| changed(**row)),
                "{n} unchanged: {}",
                press.name
            );
            let asked = said == Said::Already || (idle && said != Said::Left);
            // A key that wrote nothing names its rows by the list shown
            // now; any other, by the list the key read. Another writer may
            // have moved the lines of a list not read since (one it
            // changed cannot be followed).
            let (list, read) = if idle {
                (&now, read)
            } else {
                (press.was, false)
            };
            assert!(
                !asked
                    || press.way.is_some()
                    || press.seen.is_empty()
                    || list.get(&n).is_some_and(|at| {
                        self.acted(press.seen, *at, read)
                    }),
                "{n} not acted on: {}",
                press.name
            );
        }
    }

    /// Every note of a claim in `body` is true of the lines of its task, as
    /// `Claim::true_of` reads them (the files the other way round for an
    /// undo, whose note is the undone key's), and the task is one the key
    /// acted on. The product names a task the write deleted by its row
    /// before the key (the line it stood on, followed), any other by its
    /// row now; a task no row shows is named by its line (`line N`).
    /// `now yours` follows a note of a claim and nothing else.
    fn claims_held(
        &self,
        press: &Press<'_>,
        files: (&Files, &Files),
        now: &HashMap<usize, (usize, usize)>,
        body: &str,
    ) {
        let mut notes = body.split("; ").peekable();
        while let Some(note) = notes.next() {
            assert!(
                note != NOW_YOURS,
                "{note} follows no claim note: {}",
                press.name
            );
            if let Some(reopen) = Reopen::of(note, &mut notes) {
                self.back_held(press, (files, now), &reopen);
                continue;
            }
            let Some(mut claim) = Claim::of(press, now, body, note) else {
                continue;
            };
            claim.yours = notes.next_if_eq(&NOW_YOURS).is_some();
            claim.gone = claim.gone || self.left_blank(press, files.1, &claim);
            let held = self.claim_held(press, files, &claim);
            assert!(held, "{note} not held: {}", press.name);
            let acted = self.claim_acted(press, body, &claim);
            assert!(acted, "{note} not acted on: {}", press.name);
        }
    }

    /// A reopened task says whose claim it is back to, by its line after the
    /// key; one a clause then stopped (`stop`) lost its claim there, so it is
    /// read by its line before the key, as reopened. An undo or redo names
    /// the rows of the key it repeats: not read.
    fn back_held(
        &self,
        press: &Press<'_>,
        (files, now): ((&Files, &Files), &Rows),
        reopen: &Reopen<'_>,
    ) {
        if press.way.is_some() {
            return;
        }
        let held = if let Some(from) = reopen.stopped {
            let at = line_of(from, press.was).map(|at| self.follow(at));
            let [at] = at.as_deref().unwrap_or_default() else {
                return;
            };
            Some(Held::at(files.0, *at).reopened())
        } else {
            line_of(reopen.now, now).map(|at| Held::at(files.1, at))
        };
        let said = held.as_ref().and_then(back_to);
        let name = press.name;
        assert_eq!(said, reopen.back, "{} reopened: {name}", reopen.now);
    }

    /// Whether the line the task of `claim` stood on before the key is blank
    /// after it, for a key that is no undo or redo, or for one whose body
    /// says that task deleted or archived: a task that left is named by that
    /// row, whatever the message says of the others.
    fn left_blank(
        &self,
        press: &Press<'_>,
        after: &Files,
        claim: &Claim<'_>,
    ) -> bool {
        let was = claim.row.and_then(|n| press.was.get(&n));
        let to = was.map_or_else(Vec::new, |&at| self.follow(at));
        let blank = |&(file, at): &(usize, usize)| {
            let line = after[file].split(|b| *b == b'\n').nth(at);
            line.is_some_and(<[u8]>::is_empty)
        };
        let named = press.way.is_none() || claim.left;
        named && !to.is_empty() && to.iter().all(blank)
    }

    /// Whether the note of `claim` is true of the line of its task before
    /// the key and after it; a task the key deleted holds no line after.
    fn claim_held(
        &self,
        press: &Press<'_>,
        (before, after): (&Files, &Files),
        claim: &Claim<'_>,
    ) -> bool {
        let (before, after) = match press.way {
            Some(Action::Undo) => (after, before),
            _ => (before, after),
        };
        let held = |l| Held::at(before, l);
        if claim.gone {
            let was = claim.row.and_then(|n| press.was.get(&n));
            let to = was.map(|&at| self.follow(at));
            return to.is_some_and(|to| {
                to.is_empty()
                    || to
                        .into_iter()
                        .any(|l| claim.true_of(&held(l), &Held::default()))
            });
        }
        claim
            .at
            .is_some_and(|at| claim.true_of(&held(at), &Held::at(after, at)))
    }

    /// Whether the task of `claim` is one the key acted on: its line now,
    /// its row before the key, or the row it moved to.
    fn claim_acted(
        &self,
        press: &Press<'_>,
        body: &str,
        claim: &Claim<'_>,
    ) -> bool {
        let at = claim.at;
        let was = claim.row.and_then(|n| press.was.get(&n));
        press.seen.is_empty()
            || !claim.gone && at.is_some_and(|at| press.seen.contains(&at))
            || was.is_some_and(|&at| self.acted(press.seen, at, false))
            || claim.row.is_some_and(|r| {
                moves(body).iter().any(|m| m.1 == r.to_string())
            })
    }

    /// Whether the line `at` of a list, as it stood before another writer
    /// moved lines unless `read`, is one of `seen`; one it changed cannot be
    /// followed.
    fn acted(
        &self,
        seen: &[(usize, usize)],
        at: (usize, usize),
        read: bool,
    ) -> bool {
        let to = if read { vec![at] } else { self.follow(at) };
        to.is_empty() || to.iter().any(|l| seen.contains(l))
    }

    /// Whether the list has the keys: no field or line open, no other
    /// pane focused.
    fn list(&self) -> bool {
        matches!(self.model.key_mode(), Mode::Normal | Mode::Visual)
    }

    /// Whether a field, a prompt or a line has the keys.
    fn typing(&self) -> bool {
        matches!(self.model.keys_to(), Keys::Field | Keys::Line)
    }

    /// What a dim key keeps: the files, the list it holds, the undo steps,
    /// whether the window of `t` is open, the selection, what `.` repeats
    /// and the mode.
    fn kept(&self) -> Kept {
        let m = &self.model;
        (
            self.files(),
            m.snap.serial(),
            (m.hist.undo.len(), m.hist.redo.len()),
            m.hist.stopped.is_some(),
            m.selected_rows()
                .map(|(a, b)| m.rows[a..=b].iter().map(Row::place).collect()),
            m.again.clone(),
            m.key_mode(),
        )
    }
}

/// The action a key runs and what its hint says, when it runs one.
type Hint = Option<(Action, Answer)>;

/// The bytes of the todo file and the done file.
type Files = [Vec<u8>; 2];

/// A press and what it said.
struct Press<'a> {
    said: Option<&'a str>,
    /// The places of the rows before the key.
    was: &'a Rows,
    /// The lines the key acts on.
    seen: &'a [(usize, usize)],
    /// Undo or redo, when the key is one.
    way: Option<Action>,
    /// The key deletes the tasks it acts on.
    cut: bool,
    name: &'a str,
}

type Kept = (
    Files,
    u32,
    (usize, usize),
    bool,
    Option<Vec<Place>>,
    Option<Again>,
    Mode,
);

/// The action `key` runs now, as the list's own matcher reads it, and what
/// its hint says; `None` when it runs no action.
fn asked(model: &Model, key: &str) -> Hint {
    let Some(Outcome::Matched { action, .. }) = fed(model, key) else {
        return None;
    };
    Some((action, model.answers()(action)))
}

/// What the list's own matcher makes of `key` at its last stroke.
fn fed(model: &Model, key: &str) -> Option<Outcome> {
    let mut matcher = model.matchers.get(&model.key_mode())?.clone();
    let strokes = parse_keys(key, None).ok()?;
    strokes.into_iter().map(|s| matcher.feed(s).outcome).last()
}

/// The length of the first of the keys `key` is, when the matcher of the
/// mode stops waiting before its last stroke: it runs an action, or drops
/// the keys pending.
fn first_key(model: &Model, key: &str) -> Option<usize> {
    let all = parse_keys(key, None).ok()?;
    (1..key.len()).find(|&at| {
        let head = key.get(..at).and_then(|h| parse_keys(h, None).ok());
        head.is_some_and(|h| all.starts_with(&h))
            && fed(model, &key[..at]).is_some_and(|o| o != Outcome::Pending)
    })
}

/// Where the last of the strokes of `key` starts, when it has more.
fn last_stroke(key: &str) -> Option<usize> {
    let all = parse_keys(key, None).ok()?;
    (1..key.len()).rev().find(|&at| {
        let head = key.get(..at).and_then(|h| parse_keys(h, None).ok());
        head.is_some_and(|h| h.len() + 1 == all.len() && all.starts_with(&h))
    })
}

/// Whether `action`, lit now, changes the bytes of the files: undo, redo
/// and the keys that write on their lines, but `<Esc>` and `.` of `t`,
/// which cannot be sure, and a commit of a field with nothing typed.
fn writes(model: &Model, action: Action) -> bool {
    let again = model.again.as_ref().filter(|_| action == Action::Repeat);
    let unchanged = model.edit.as_ref().is_some_and(Draft::unchanged);
    let unsure = action == Action::Cancel
        || action == Action::Commit && unchanged
        || again.is_some_and(|a| a.action() == Action::ToggleStart);
    let history = matches!(action, Action::Undo | Action::Redo);
    (history || writes_line(action)) && !unsure
}

/// Changes the todo file in `dir` as another writer would: a line `arg`
/// picks gets more text, goes, or gets a twin, or a line comes first.
/// Tells where each line went: none when it changed, went or got a twin, or
/// a twin of it went (no reader can tell which one); and where its task
/// went: an edited line stays, and a line with the text of one that came or
/// went may be any line of its run of equal lines now.
fn rewrite(dir: &Path, op: u8, arg: usize) -> (Wents, Wents) {
    let path = dir.join("todo.txt");
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let n = lines.len();
    let at = arg % n.max(1);
    let matches = op >= REWRITE && op & 8 != 0;
    let op = if at < n { op % 4 } else { 3 };
    let before = lines.clone();
    let twin = match op {
        // With bit 3, the text added is one the search `A` matches.
        0 => {
            lines[at].push_str(if matches { " +A" } else { " +r" });
            None
        }
        1 => Some(lines.remove(at)),
        2 => {
            lines.insert(at, lines[at].clone());
            Some(lines[at].clone())
        }
        _ => {
            lines.insert(0, LINES[arg % LINES.len()].into());
            Some(lines[0].clone())
        }
    };
    let text = lines.iter().fold(String::new(), |all, l| all + l + "\n");
    fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    let went = |i: usize| match (op, i.cmp(&at)) {
        _ if op == 1 && twin.as_ref() == Some(&before[i]) => Vec::new(),
        (0..=2, Ordering::Equal) => Vec::new(),
        (1, Ordering::Greater) => vec![i - 1],
        (2, Ordering::Greater) | (3, _) => vec![i + 1],
        _ => vec![i],
    };
    let moved: Wents = (0..n).map(went).collect();
    let kept = same_task([&before, &lines], twin.as_deref(), at, &moved);
    (moved, kept)
}

/// Where each task went, given where each line did: see `rewrite`. With
/// no `twin`, the line `at` was edited and stays; else a line with the text
/// that came or went may be any line of its run of equal lines now: those
/// just after where the nearest earlier line with other text went.
fn same_task(
    [before, after]: [&[String]; 2],
    twin: Option<&str>,
    at: usize,
    moved: &Wents,
) -> Wents {
    let task = |(i, to): (usize, &Vec<usize>)| match twin {
        None if i == at => vec![i],
        Some(t) if before[i] == t => {
            let from = (0..i).rev().find(|&k| before[k] != t);
            let from = from.map_or(0, |k| moved[k][0] + 1);
            (from..after.len()).take_while(|&j| after[j] == t).collect()
        }
        _ => to.clone(),
    };
    moved.iter().enumerate().map(task).collect()
}

/// For each line of a file, the lines it may now be.
type Wents = Vec<Vec<usize>>;

/// The places a sticky row at `at` may be at after a reading, given where
/// each line of the todo file went.
fn followed(at: Place, kept: Option<&[Vec<usize>]>) -> Vec<Place> {
    match kept {
        Some(map) if at.source == Source::Todo => map
            .get(at.nr.index())
            .into_iter()
            .flatten()
            .filter_map(|&i| Nr::from_index(i))
            .map(|nr| Place { nr, ..at })
            .collect(),
        _ => vec![at],
    }
}

/// Another writer changes the file between the count and the key, and the
/// list reads it then when `op` says the watcher does, else only after the
/// key.
fn behind(
    side: &mut Side,
    (op, arg, count, key): (u8, usize, &str, &str),
    trail: &[String],
) {
    if side.model.matchers.values().any(Matcher::cancels) {
        keys(&mut side.model, "<Esc>");
    }
    keys(&mut side.model, count);
    let (moved, kept) = rewrite(side.dir.path(), op, arg);
    if op & 4 == 0 {
        side.moved = Some(moved);
    } else {
        side.reading(Some(&kept), |m| drop(reload(m)), trail);
    }
    side.checked(key, trail);
    side.moved = None;
    // A key that read the file left every line where the list now has it;
    // one that did not leaves the reading to move the sticky rows.
    let unread = !side.read();
    side.reading(unread.then_some(&kept[..]), |m| drop(reload(m)), trail);
}

/// A minute tick, its reading done at once.
fn minute(model: &mut Model) {
    let msg = load_of(model.update(Msg::Minute)).read();
    model.update(msg);
}

/// A turn of the wheel: an input that is no key, so no hint checks it, and
/// that finds the new day as any input does. It turns on the status line,
/// which scrolls nothing; an open popup scrolls, as it does wherever the
/// wheel turns.
fn wheel(model: &mut Model) {
    let at = Position::new(0, model.height - 1);
    let (gesture, shift) = (Gesture::Wheel { up: false }, false);
    model.update(Msg::Mouse(Mouse { gesture, at, shift }));
}

/// Whether a press kept every line of `before` but the `seen` ones (a file
/// and a line each): all still there, in their order, and, `in_place`
/// when it moves no line and keeps their number, each where it was. Lines
/// it adds may go anywhere. A `written` line, a dependent the press says it
/// unblocked or relinked (by its line after the write), may change in its
/// `dep:` but nowhere else; one it says it stopped, in its claim tags.
fn kept_lines(
    before: &[Vec<u8>; 2],
    after: &[Vec<u8>; 2],
    seen: &[(usize, usize)],
    written: &[Written],
    in_place: bool,
) -> bool {
    (0..2).all(|file| {
        let was: Vec<_> = before[file].split(|b| *b == b'\n').collect();
        let now: Vec<_> = after[file].split(|b| *b == b'\n').collect();
        let mut others = was
            .iter()
            .enumerate()
            .filter(|(i, _)| !seen.contains(&(file, *i)));
        let same = |line: &[u8], (j, now): (usize, &[u8])| {
            now == line
                || written.iter().any(|(at, same)| {
                    *at == (file, j) && same.holds(now, line)
                })
        };
        if in_place && was.len() == now.len() {
            others.all(|(i, line)| same(line, (i, now[i])))
        } else {
            let mut rest = now.iter().map(|l| &l[..]).enumerate();
            others.all(|(_, line)| rest.any(|l| same(line, l)))
        }
    })
}

/// Whether a written line, now and before, differs only as the press says.
#[derive(Clone)]
enum Same {
    /// Only its `dep:` tags differ: a dependent unblocked or relinked.
    Deps,
    /// It is its line before without its claim tags, and its clause names
    /// the owner of that line (see `claim_cut`): a dependent stopped.
    Cut(Option<String>),
}

impl Same {
    fn holds(&self, now: &[u8], was: &[u8]) -> bool {
        match self {
            Self::Deps => but_deps(now) == but_deps(was),
            Self::Cut(holder) => claim_cut(holder.as_deref(), now, was),
        }
    }
}

/// A line a press says it wrote, with how it may differ.
type Written = ((usize, usize), Same);

/// The file and line of each row shown, by its place.
fn shown(model: &Model) -> Rows {
    let rows = model.rows.iter().enumerate();
    rows.map(|(i, r)| {
        let file = usize::from(r.source == Source::Done);
        (model.place(i), (file, r.nr.index()))
    })
    .collect()
}

/// The line a name in a message stands for: the line of the row it is the
/// place of in `rows`, or the one a task no row shows is named by (`line N`,
/// `done:N`); none for a place that is no row.
fn line_of(
    name: &str,
    rows: &HashMap<usize, (usize, usize)>,
) -> Option<(usize, usize)> {
    let line = |n: &str| n.parse::<usize>().ok().map(|n| n.saturating_sub(1));
    match name.strip_prefix("line ") {
        Some(n) => Some((0, line(n)?)),
        None => match name.strip_prefix("done:") {
            Some(n) => Some((1, line(n)?)),
            None => rows.get(&name.parse().ok()?).copied(),
        },
    }
}

/// The lines of `rows` that the names in a message are the places of; a
/// place that is no row fails. A task with no row is named by its line
/// (`line N`, `done:N`), which no row may show: a row is named by its place.
/// Only a task named by its `id:` has no line here; any other name fails.
fn lines_of(
    names: &[String],
    rows: &HashMap<usize, (usize, usize)>,
    name: &str,
) -> Vec<(usize, usize)> {
    let lines = names.iter().filter_map(|n| {
        let at = line_of(n, rows);
        match at {
            None => assert!(n.starts_with("id:"), "no row {n}: {name}"),
            Some(at) if n.parse::<usize>().is_err() => {
                assert!(
                    !rows.values().any(|r| *r == at),
                    "{n} is a row: {name}"
                );
            }
            Some(_) => {}
        }
        at
    });
    lines.collect()
}

/// The task a press reopened (`N reopened as M`) is named by a row of the
/// list `now`, but an undo names it as the key read it: a row of the list
/// before, or a line of the file (`read`).
fn reopened_as(press: &Press<'_>, now: &Rows, read: &Rows) {
    for n in REOPENED_AS.iter().flat_map(|w| after(press.said, w)) {
        let rows = match (press.way, n.starts_with("line ")) {
            (Some(Action::Undo), false) => press.was,
            (Some(Action::Undo), true) => read,
            _ => now,
        };
        lines_of(&[n], rows, press.name);
    }
}

/// The names a message gives after `word`, up to the next `;` or what
/// follows the row of a task that came back still done.
fn after<'a>(message: Option<&'a str>, word: &str) -> Vec<String> {
    let said = message.unwrap_or_default().split(word).skip(1);
    let clause = |s: &'a str| {
        let s = s.split(';').next().unwrap_or_default();
        s.trim_end_matches(STILL_DONE).split(", ")
    };
    let names = said.flat_map(clause);
    names.map(|n| n.trim().to_owned()).collect()
}

/// The words of the clauses that name a row before and a row after the
/// write: a task moved to a row, moved back from one, or reopened as one.
const MOVES: [&str; 4] =
    [MOVED_TO, MOVED_BACK, REOPENED_AS[0], REOPENED_AS[1]];

const MOVED_TO: &str = " moved to ";
const MOVED_BACK: &str = " moved back from ";
/// What says a task left the done file: reopened, or back still done.
const REOPENED_AS: [&str; 2] = [" reopened as ", " is back as "];
/// What follows the row of a task that came back still done.
const STILL_DONE: &str = ", still done";
/// The clause of a task a write archived: the task is named by its place
/// before the key, and is a row of the list no more.
const ARCHIVED_TO: &str = "archived to ";

/// What a clause says of a task it names: changed, already as asked, or
/// left alone by a paste (`changed since`).
#[derive(Clone, Copy, PartialEq)]
enum Said {
    Changed,
    Already,
    Left,
}

/// The place of each row of a list: its file and its line.
type Rows = HashMap<usize, (usize, usize)>;

/// Which list the row a message names is of.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// The list shown at the press: the row of a task deleted, or the one a
    /// task moved, was reopened or was archived from.
    Before,
    /// The list left by the write: a task unblocked or relinked, the row
    /// it was reopened as, and any other task named.
    After,
    /// Either list: the row a task moved to, or back from, where a line
    /// moved past can leave the same bytes; `moves` checks its line.
    Placed,
}

impl At {
    /// The lists a row of this kind may be of.
    fn lists<'a>(self, now: &'a Rows, was: &'a Rows) -> Vec<&'a Rows> {
        match self {
            Self::Before => vec![was],
            Self::After => vec![now],
            Self::Placed => vec![now, was],
        }
    }
}

/// What the clause `c` says of the task it names.
fn said_of(c: &str) -> Said {
    if c.contains(" already ") {
        Said::Already
    } else if c.contains(" changed since") {
        Said::Left
    } else {
        Said::Changed
    }
}

/// Whether the clause `c` names its task by the row it had before the key:
/// the clause of a task archived (`archived`: the next clause says so).
fn turned(c: &str, archived: bool) -> bool {
    archived
        || [MOVED_TO, REOPENED_AS[0], REOPENED_AS[1]]
            .iter()
            .any(|w| c.contains(w))
        || [" deleted", " moved", " moved back"]
            .iter()
            .any(|w| c.ends_with(w))
}

/// The task `archived to done.txt as N` names (its row, or `done:N`; not its
/// `id:`) is on a line of the done file the key wrote on: one not as it was
/// in `files` (before, after), or a line `seen` (a finished move may write
/// the same bytes over its copy).
fn archived_as(
    now: &Rows,
    said: &str,
    files: (&Files, &Files),
    seen: &[(usize, usize)],
) {
    let wrote_on = |at| touched(files.0, files.1, at) || seen.contains(&at);
    let clauses = said.split(STICKY).next().unwrap_or(said).split(';');
    for clause in clauses.filter(|c| c.contains(ARCHIVED_TO)) {
        for at in lines_of(&after(Some(clause), " as "), now, said) {
            assert!(
                at.0 == 1 && wrote_on(at),
                "{at:?} is not the line the key archived to: {said}"
            );
        }
    }
}

/// The tasks the clauses of `body` name by their place: the first number of
/// a clause (`N`, `task N`; not a line, `line N`, or a count, `N task` or
/// `N tasks`), the tasks after `unblocked `, `relinked `, ` moved to ` and
/// ` reopened as ` and ` moved back from `. Each with what its clause says
/// of the task, and the list its row is of: as a press that writes names
/// them, but an `undo` turns the rows of a delete, a move and a reopening
/// round, the list before for the list after.
fn named_places(body: &str, undo: bool) -> Vec<(usize, Said, At)> {
    let body = body.split(STICKY).next().unwrap_or(body);
    let clause = |(c, archived): (&str, bool)| {
        // `claims_held` checks a note of a claim.
        if CLAIMS.iter().any(|w| c.contains(w)) {
            return Vec::new();
        }
        let words: Vec<_> = c.trim().split([' ', ',']).collect();
        let skip = usize::from(words[0] == "task");
        let verb = words.get(skip + 1).copied();
        let counted = verb.is_some_and(|n| ["task", "tasks"].contains(&n));
        let first = words[skip].parse().ok().filter(|_| !counted);
        let said = said_of(c);
        let turned = turned(c, archived);
        let side = |at: At| match at {
            At::Before if undo => At::After,
            At::After if undo && turned => At::Before,
            At::Before | At::After | At::Placed => at,
        };
        let at = |words: &[&str], list: At| {
            let names: Vec<_> =
                words.iter().flat_map(|w| after(Some(c), w)).collect();
            let numbers: Vec<usize> =
                names.iter().filter_map(|n| n.parse().ok()).collect();
            let mut once = numbers.clone();
            once.sort_unstable();
            once.dedup();
            assert_eq!(once.len(), numbers.len(), "{c:?} names a task twice");
            numbers
                .into_iter()
                .map(|n| (n, said, list))
                .collect::<Vec<_>>()
        };
        let mut named = at(&["unblocked ", "relinked "], At::After);
        named.extend(at(&REOPENED_AS, side(At::After)));
        named.extend(at(&[MOVED_TO, MOVED_BACK], At::Placed));
        let own = if turned { At::Before } else { At::After };
        // The task an undo takes out was a row of the list before it.
        let own = if undo && verb == Some("added") {
            At::Before
        } else {
            side(own)
        };
        named.extend(first.map(|n| (n, said, own)));
        named
    };
    let clauses: Vec<_> = body.split(';').collect();
    // A task is archived when the clause after its own says so.
    let next = clauses.iter().skip(1).map(|c| c.contains(ARCHIVED_TO));
    let archived = next.chain([false]);
    clauses
        .iter()
        .copied()
        .zip(archived)
        .flat_map(clause)
        .collect()
}

/// Whether the line `at` (a file and a line) is not as it was: another text
/// there, or a twin of it added or taken out elsewhere.
fn touched(before: &Files, after: &Files, (file, at): (usize, usize)) -> bool {
    let line = |text: &Files| {
        let lines = || text[file].split(|b| *b == b'\n');
        let this = lines().nth(at);
        let twins = lines().filter(|l| Some(l) == this.as_ref()).count();
        (this.map(<[u8]>::to_vec), twins)
    };
    line(before) != line(after)
}

/// The places each task of a message says it moved from and to, as it names
/// them: `2 moved to 4`, `4 moved back from 2` (to 4), `line 1 moved to 1`;
/// `2 moved` and `2 moved back` leave it on its row.
fn moves(message: &str) -> Vec<(String, String)> {
    let parts = message.split(STICKY).next().unwrap_or(message).split(';');
    // A name is a word, `line N` kept as one (`line:N`) while the part is
    // read; `lines_of` places it. `2 tasks moved` is a count.
    let place = |word: &str| word.replace("line:", "line ");
    let said = |part: &str| {
        let part = part.replace("line ", "line:");
        let (n, rest) = part.trim().split_once(" moved")?;
        let n = n.split_whitespace().last()?;
        let n = (!n.starts_with("task")).then(|| place(n))?;
        let row = |t: &str| t.split_whitespace().next().map(place);
        match rest {
            "" | " back" => Some((n.clone(), n)),
            _ => match rest.strip_prefix(" to ") {
                Some(to) => Some((n, row(to)?)),
                None => Some((row(rest.strip_prefix(" back from ")?)?, n)),
            },
        }
    };
    parts.filter_map(said).collect()
}

/// The names of the tasks a message says it archived: the clause that says
/// `N done: ` or `N won't do: ` and is followed by one that says where it
/// went.
fn archived(message: &str) -> Vec<String> {
    let parts: Vec<_> = message.split(';').map(str::trim).collect();
    let next = parts.iter().skip(1).map(|p| p.starts_with(ARCHIVED_TO));
    let said = |p: &str| {
        let ends = [" done: ", " won't do: "];
        ends.iter()
            .find_map(|e| p.split_once(e))
            .map(|(n, _)| n.to_owned())
    };
    let before = parts.iter().zip(next).filter(|(_, n)| *n);
    before.filter_map(|(p, _)| said(p)).collect()
}

/// The names of the parts of a message that say `N deleted`.
fn deleted(message: Option<&str>) -> Vec<String> {
    let parts = message.unwrap_or_default().split(';');
    parts
        .filter_map(|p| Some(p.trim().strip_suffix(" deleted")?.to_owned()))
        .collect()
}

/// A `:` command on one task, the byte after `op` picking the row: `do` or
/// `del` of a row by its place, by its `id:` or of the place after the last
/// row, which can be a line of the file. It must write on the row at that
/// place and no other line, and name that row; past the last row it is no
/// task and writes nothing.
fn colon(side: &mut Side, op: u8, arg: u8, trail: &mut Vec<String>) {
    let how = usize::from(op - COLON.start());
    trail.push(":".to_owned());
    side.checked(":", trail);
    if side
        .model
        .line
        .as_ref()
        .is_none_or(|l| !l.field.text().is_empty())
    {
        return;
    }
    // the list as it is when `<CR>` runs the command: `:` lets go of the
    // sticky tasks
    let rows = shown(&side.model);
    let (by_id, past) = (how / 2 == 1, how / 2 == 2);
    let place = if past {
        rows.len() + 1
    } else {
        1 + usize::from(arg) % rows.len().max(1)
    };
    let row = rows.get(&place).copied();
    let files = side.files();
    let id = row.and_then(|(file, at)| {
        let line = Line::parse(files[file].split(|b| *b == b'\n').nth(at)?);
        let id = line.tags().id?;
        Some(String::from_utf8_lossy(id).into_owned())
    });
    // an `id:` that todo.txt holds is the task there, whichever row it was
    // taken from
    let tag = id.as_deref().filter(|_| by_id);
    let row = tag.and_then(|t| in_todo(&files, t)).or(row);
    let place = row
        .and_then(|r| rows.iter().find(|(_, shown)| **shown == r))
        .map_or(place, |(p, _)| *p);
    let target = tag.map_or_else(|| place.to_string(), |t| format!("id:{t}"));
    let text = format!("{} {target}", ["do", "del"][how % 2]);
    trail.push(format!("{text}<CR>"));
    keys(&mut side.model, &text);
    side.opened = row.into_iter().collect();
    side.checked("<CR>", trail);
    side.opened.clear();
    let said = side.model.message.text();
    let Some(row) = row else {
        let want = format!("no task {place}");
        assert_eq!(said, Some(want.as_str()), "{trail:?}");
        return;
    };
    // a place is named whatever the outcome; an `id:` may be refused as
    // ambiguous, so it is named when it wrote
    if !by_id || side.files() != files {
        // the row where it is now, else where it was
        let now = shown(&side.model);
        let at = now
            .iter()
            .find(|(_, r)| **r == row)
            .map_or(place, |(p, _)| *p);
        let said = said.unwrap_or_default();
        let named = [format!("{at} "), format!("task {at} ")];
        assert!(
            named.iter().any(|n| said.starts_with(n)),
            "{said:?} is not row {at}: {trail:?}"
        );
    }
}

/// The line of todo.txt that carries `id:` with the value `id`.
fn in_todo(files: &Files, id: &str) -> Option<(usize, usize)> {
    let mut lines = files[0].split(|b| *b == b'\n');
    let at =
        lines.position(|l| Line::parse(l).tags().id == Some(id.as_bytes()))?;
    Some((0, at))
}

/// The words of a line but the tags `drop` picks, as the core parses them.
fn but_tags(line: &[u8], drop: impl Fn(&TokenView<'_>) -> bool) -> Vec<&[u8]> {
    let tagged = |w: &&[u8]| Line::parse(w).tokens().any(|t| drop(&t));
    line.split(|b| *b == b' ').filter(|w| !tagged(w)).collect()
}

/// The words of a line but its `dep:` tags.
fn but_deps(line: &[u8]) -> Vec<&[u8]> {
    but_tags(line, |t| t.is_tag(b"dep"))
}

/// Builds a todo file and a run of keys from `data` and presses them over
/// a list, each key checked against its hint, and sometimes changes the
/// file behind the list's back.
///
/// The first byte picks the config, one bit each: the sidebar (1), the
/// archived tasks (2), the width (4), the detail panel (8) and the automatic
/// archive (16); its top three bits, when `AGAIN_TOP` with the archived
/// tasks, add `AGAIN`, and when `DEPENDENTS_TOP`, add `DEPENDENTS` to the
/// lines a byte may pick. The second, modulo 7 and capped at the
/// bytes left, is how many bytes follow it, each picking a line of the file.
/// Each byte after those is a key; one at `0xF0` and above is, while the
/// list is shown, a rewrite instead, its low bits picking which (see
/// `rewrite`, `behind`): the next byte picks the line, the two after it the
/// count and the key pressed then. One in `AFTER` is the same with an undo
/// or a redo pressed then, and one byte after it. One in `COLON` is, while
/// the list is shown, a `:` command instead (see `colon`): the next byte
/// picks its row. `MINUTE` and `DAY` are the clock moving instead; `DUE` and
/// `UNOWN` press `gD`, and `gT` for `owner:agent2`.
///
/// # Panics
///
/// When a key does not do what its hint said.
pub fn hints_property(data: &[u8]) {
    let [setup, lines, rest @ ..] = data else {
        return;
    };
    let lines = usize::from(*lines % 7).min(rest.len());
    let (picked, steps) = rest.split_at(lines);
    let more: &[&str] = if setup >> 5 == DEPENDENTS_TOP {
        &DEPENDENTS
    } else {
        &[]
    };
    let pool: Vec<&str> = LINES.iter().chain(more).copied().collect();
    let todo = picked.iter().fold(String::new(), |all, b| {
        all + pool[usize::from(*b) % pool.len()] + "\n"
    });
    let mut side = Side::new(todo.as_bytes(), *setup);
    let mut trail = vec![format!("{todo:?} {setup}")];
    let mut bytes = steps.iter().copied();
    while let Some(op) = bytes.next() {
        step(&mut side, op, &mut bytes, &mut trail);
    }
}

/// One step: the byte `op` picks what it is, and the bytes it takes follow
/// it. Any but a key, `MINUTE` and `DAY` waits for the list to be shown.
fn step(
    side: &mut Side,
    op: u8,
    bytes: &mut impl Iterator<Item = u8>,
    trail: &mut Vec<String>,
) {
    if op == MINUTE {
        trail.push("minute".to_owned());
        side.reading(None, minute, trail);
    } else if op == DAY {
        trail.push("day".to_owned());
        let day = SignedDuration::from_hours(24);
        side.clock.set(side.clock.get() + day);
        side.reading(None, wheel, trail);
    } else if !side.list() {
        key_step(side, op, trail);
    } else if COLON.contains(&op) {
        colon(side, op, bytes.next().unwrap_or(0), trail);
    } else if op >= REWRITE || AFTER.contains(&op) {
        let mut next = || usize::from(bytes.next().unwrap_or(0));
        let arg = next();
        let (count, key) = if op >= REWRITE {
            (["", "2", "3"][next() % 3], STALE[next() % STALE.len()])
        } else {
            ("", ["u", "<C-r>"][usize::from(op & 8 != 0)])
        };
        trail.push(format!("rewrite {op} {arg} {count}{key}"));
        behind(side, (op, arg, count, key), trail);
    } else {
        key_step(side, op, trail);
    }
}

/// Presses the key `op` picks and, if it opened a field, types what follows
/// it; nothing is sent otherwise. The `<CR>` that ends it, and any later one
/// while the field stays open, is checked against the lines of the key that
/// opened the field.
fn key_step(side: &mut Side, op: u8, trail: &mut Vec<String>) {
    let (key, then) = match op {
        DUE => ("gD", ""),
        UNOWN => ("gT", "owner:agent2<CR>"),
        _ => KEYS[usize::from(op) % KEYS.len()],
    };
    trail.push(key.to_owned());
    let opens = side.seen(key);
    side.checked(key, trail);
    let text = then.strip_suffix("<CR>").filter(|_| side.typing());
    if let Some(text) = text {
        trail.push(format!("{text}<CR>"));
        keys(&mut side.model, text);
        side.opened = opens;
        side.checked("<CR>", trail);
    }
    if !side.typing() {
        side.opened.clear();
    }
}

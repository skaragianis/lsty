//! The property the fuzz target `hints` checks: a run of keys over a list,
//! the files sometimes changed behind its back, against what the hint of
//! each key said the key would do.

use std::{
    any::Any,
    cell::Cell,
    collections::HashMap,
    fs,
    mem::take,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use jiff::{SignedDuration, Timestamp};
use lsty_cli::inline_command;
use lsty_core::{
    config::{Config, Hidden},
    errs::{Notice, Source},
    keys::{Action, Matcher, Mode, Outcome, Stroke, parse_keys},
    todotxt::{Line, TokenView},
};
use tempfile::TempDir;

mod archived;
mod behind;
mod claims;
mod clip;
mod colon;
mod failed;
mod finished;
mod hinted;
#[cfg(test)]
mod lies;
mod lines;
mod pressed;
mod remembered;
mod said;
mod same;
mod twins;
mod waits;

use archived::claimed_by;
use behind::{
    bare_behind, followed, rewrites, rewriting, tag_behind, tag_of, unfollowed,
};
use claims::{
    Claim, Held, Reopen, back_to, echoes_held, heads, said_held,
    said_of_lines, touched,
};
use clip::{Clip, RETYPE, clip_held, retyped};
#[cfg(test)]
pub(crate) use lies::{GATE, Gate, Lie, Pair};
use lines::{
    archived_held, done_held, done_of, line_at, line_named, line_of, unshown,
    with_id,
};
#[cfg(test)]
pub(crate) use pressed::{Kinds, SEEN};
use pressed::{Press, way_of};
use said::{
    By, Clause, Echo, Kind, Link, Message, Name, Of, Said, Tagged, Via,
};
#[cfg(test)]
pub(crate) use said::{
    ClauseKind, Is, KindName, Over, Shut, Sub, Unkept, Unwritten,
    clause_kinds, unchecked,
};
use same::{Same, Written, follows};
use waits::{
    blocked, cycle_in, found_by, loop_in, loops_said, waits_on, waits_on_one,
};

pub use crate::field::fuzz::field_property;
use crate::{
    cmdline::{full_name, split_line},
    field::is_sep,
    focus::Keys,
    hints::dim,
    history::Again,
    insert::Draft,
    line::LineKind,
    messages::{Tone, notice},
    model::{Model, Owed},
    msg::Msg,
    press::{Answer, Command, opens_field, writes_line},
    prompt::Kind as PromptKind,
    rows::Row,
    test_util::{
        Board, NOW, alone, deps, files, instant, keys, load_of, reload,
        screen, started, workdir,
    },
    track::Place,
    words::split_words,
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
/// first byte are `DEPENDENTS_TOP`: a done prerequisite, a task that waits
/// for it and is claimed by an agent, or by the person, and a done task an
/// agent had started. A byte picks one by its remainder of the length, as for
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

/// A recurring task, which `x` makes the next of: a line a list may hold
/// besides `LINES` when the top three bits of the first byte are
/// `RECURRING_TOP` and the archived tasks are shown.
const RECURRING: &str = "R rec:1d due:2026-09-30";

/// The top three bits of the first byte that, with the archived tasks
/// shown, add `RECURRING` to the lines.
const RECURRING_TOP: u8 = 0b110;

/// The done file, shown when the config shows archived tasks.
const DONE: &str = "x 2026-09-01 Old\nx 2026-09-01 Kept id:o\n";

/// A done line whose text starts as the done mark, which a reopen dates:
/// the done file ends with it, and the done tasks are hidden, when the top
/// three bits of the first byte are `AGAIN_TOP` and the archived tasks are
/// shown (no saved seed has both, so the others keep their files).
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

/// The keys pressed: a key, and what is typed after it, then `<CR>`. A step
/// byte picks one by its remainder of the length, which the type fixes: the
/// saved seeds depend on it, so an entry is never added or moved here.
/// Another key takes a byte of its own, as `DUE` and `UNOWN` do.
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
    ("/", "A"),
    ("/", "zzz"),
    ("<C-w>2", ""),
    ("<C-w>3", ""),
    ("<C-w>1", ""),
    DATED,
    TAGGED,
    ("a", "Z"),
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

/// The step byte with which another program writes the line `x` at the
/// end of the todo file, which cannot take an `id:` (it would become a
/// done mark), and `G` goes to it.
const BARE: u8 = 0xE8;

/// The step byte that presses `go`, which an archived task with no id
/// refuses. No seed holds it, so the seeds keep their keys.
const GO: u8 = 0xB8;

/// The step byte that retypes the cursor's task as `Z dep:b`, the text a
/// person gives to make a task depend on `b`. Seeds hold it, each as the
/// field save it was written for.
const DEP_ONLY: u8 = 0xB9;

/// The step byte with which another program adds a task that is only
/// `dep:b` (a person cannot type one), which a `dd` of its prerequisite
/// would leave with tags alone. No seed holds it, so the seeds keep
/// their keys.
const TAGS_BEHIND: u8 = 0x92;

/// The step byte that puts text of another program on the clipboard: the
/// next byte picks it from `FOREIGN`. No seed held it, so the seeds keep
/// their keys.
const CLIP: u8 = 0xBA;

/// The texts `CLIP` puts on the clipboard: line breaks of each kind, a
/// carriage return and line feed, an empty line, a trailing line feed. No
/// line of the pool is one, so none is the last yank.
const FOREIGN: [&str; 5] = [
    "w1\nw2",
    "w1\r\nw2\n",
    "w1\n\nw2",
    "w1\rw2\u{2028}w3",
    " w1 \n",
];

/// The step byte that hides blocked tasks and shows archived ones, by
/// `:set`. No other seed holds it, so the others keep their keys.
const HIDE: u8 = 0xB4;

/// The step bytes that start the task under the cursor by typing its
/// `started:`, into the field of `a`, then into the prompt of `gt`. No
/// other seed holds them, so the others keep their keys.
const STARTS: std::ops::RangeInclusive<u8> = 0xB5..=0xB6;

/// The step byte for the clock reaching a minute, whatever has the keys.
/// It and `DAY` are none of the bytes the other seeds hold.
const MINUTE: u8 = 0xB0;

/// The step byte for the clock a day later. The next key finds the day.
const DAY: u8 = 0xB1;

/// The step byte for a count or a selection, an outside edit, then a key
/// that opens a prompt on the tasks they covered and the text that ends it
/// (see `OPENERS`). The edit is as one at `REWRITE` with the low four bits
/// of the byte after the line. The byte is none of those the seeds hold.
const OPENER: u8 = 0xB3;

/// The keys of `KEYS` and `UNOWN` that open a prompt, each with the text
/// that fills it: what `OPENER` presses.
const OPENERS: [(&str, &str); 3] = [DATED, TAGGED, UNOWNED];

/// The step byte for a field or a prompt opened on the cursor's task, a
/// count's or a selection's, an outside edit read while it is open, and the
/// text that ends it; a second edit may come between a refused `<CR>` and
/// the next (see `rewriting`). The byte is none of those the seeds hold.
const AMID: u8 = 0xB7;

/// The keys `AMID` presses, each with the text that fills its field or
/// prompt.
const AMIDST: [(&str, &str); 4] = [("a", "Z"), DATED, TAGGED, UNOWNED];

/// The keys of `KEYS` that open a prompt, each with the text that fills it.
const DATED: (&str, &str) = ("gd", "2030-01-01");
const TAGGED: (&str, &str) = ("gt", "k:v");

/// What `STARTS` types into the field of `a`; the prompt of `gt` takes it
/// without its space.
const START: &str = " started:2026-09-29T0900Z";

/// `UNOWN`'s key, with the text that fills its prompt.
const UNOWNED: (&str, &str) = ("gT", "owner:agent2");

/// A line no file has: what a prompt that may write on none is given.
const NOWHERE: (usize, usize) = (usize::MAX, usize::MAX);

/// The file and line of `p`, as the checks name a line.
fn line(p: Place) -> (usize, usize) {
    (usize::from(p.source == Source::Done), p.nr.index())
}

/// A step byte in this range is a rewrite as one at `REWRITE` is, but the
/// key pressed after it is an undo, or with bit 3 a redo, and no byte
/// follows but the line. The range is none of the bytes the seeds hold.
const AFTER: std::ops::RangeInclusive<u8> = 0xA0..=0xAF;

/// A step byte of these is one of `AFTER` whose edit moves the `id:` of
/// the line to the next one; the first presses an undo, the second a redo.
/// The bytes are none the seeds held before them.
const SHIFT: [u8; 2] = [0x94, 0x9C];

/// As `SHIFT`, for the done file: its `id:` moves to the next done line,
/// or, when it cannot, the line gets a twin at the end of the file. The
/// bytes are none the seeds held before them.
const DONE_SHIFT: [u8; 2] = [0x95, 0x9F];

/// Step bytes of `AFTER` whose edit gives the `id:` of a line to another
/// line of the todo file, as `behind::Reid` picks them: copied there (a
/// twin made), moved there, or the two lines' ids swapped. The first of
/// each pair presses an undo, the second a redo. The bytes are none the
/// seeds held before them.
const REIDS: [[u8; 2]; 3] = [[0xC4, 0xCC], [0xC5, 0xCD], [0xC6, 0xCE]];

/// A list and the folder of its files.
struct Side {
    dir: TempDir,
    model: Model,
    /// Where each line of the file another writer changed went, while the
    /// list has not read it: none when it changed, went or got a twin. None
    /// once the key left it unread, and once `behind` has checked the key.
    moved: Option<Vec<Vec<usize>>>,
    /// While the field a key opened is open, the lines that key was to
    /// write on.
    opened: Lines,
    /// The list's clock.
    clock: Rc<Cell<Timestamp>>,
    /// The clipboard, which holds what the list last copied.
    board: Board,
    /// The dependents the lines of the clipboard hold.
    clip: Clip,
    /// The counts of each step of the undo and redo stacks.
    steps: claims::Steps,
    /// The last selection, while the fuzz knows which lines it held.
    last: Option<remembered::Remembered>,
    /// The files before the last key, in a list that keeps them: only the
    /// replay of a failed run, which says them ([`hints_property`]).
    before_key: Option<Files>,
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
        let board = Board::default();
        deps.clipboard = Box::new(board.clone());
        let mut model = started(deps);
        let width = if setup & 4 == 0 { 60 } else { 120 };
        model.update(Msg::Resize(width, 24));
        Self {
            dir,
            model,
            moved: None,
            opened: Vec::new(),
            clock,
            board,
            clip: Clip::default(),
            steps: claims::Steps::default(),
            last: None,
            before_key: None,
        }
    }

    /// Lets the list read, as `read` does, and checks that no row is sticky
    /// after it but one that was, its task still out of the filter: a
    /// reading that is not the list's own write holds no row of its own.
    /// `kept` is where each line of either file went, for the task of an
    /// edited or twinned line; without it no line moves. A panel step still
    /// owed is the person's own and is settled first, as every reading
    /// settles it.
    fn reading(
        &mut self,
        kept: Option<&behind::Helds>,
        read: impl FnOnce(&mut Model),
        trail: &[String],
    ) {
        self.model.flush_refilter();
        let held: Vec<Vec<Place>> = (self.model.rows.iter())
            .filter(|r| r.sticky)
            .map(|r| followed(r.place(), kept))
            .collect();
        read(&mut self.model);
        let m = &self.model;
        let scope = m.scope();
        let rows = || m.rows.iter().filter(|r| r.sticky);
        let now: Vec<Place> = rows().map(Row::place).collect();
        if let Some(i) = unfollowed(&held, &now) {
            panic!(
                "sticky row {:?} was not sticky before the reading ({} rows \
                 sticky, {} before): {trail:?}",
                now[i],
                now.len(),
                held.len()
            );
        }
        for row in rows() {
            let task = m.snap.task(row.id);
            assert!(
                task.is_some_and(|t| !scope.holds(&m.snap, t)),
                "sticky row {:?} is in the filter: {trail:?}",
                row.place()
            );
        }
    }

    /// The list shown, while it has not read the files on disk: the key
    /// left them as they were (`files`, before and after it). The checks
    /// then read the lines of the list, which follow nowhere.
    fn unread(&mut self, files: [&Files; 2], name: &str) -> Option<Files> {
        let read = self.read();
        assert!(read || files[0] == files[1], "wrote, list unread: {name}");
        if read {
            return None;
        }
        self.moved = None;
        let snap = &self.model.snap;
        Some([snap.todo().to_bytes(), snap.done().to_bytes()])
    }

    /// Presses `key` and checks it against its hint: a dim key changes
    /// nothing but its message (see [`Side::dim_kept`]); a lit one that writes
    /// tasks either writes, or writes nothing and says why as an alert; and
    /// a key writes only on the lines the person saw (see [`Side::rows`]).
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
    #[expect(clippy::too_many_lines, reason = "one press read in order")]
    fn pressed(&mut self, key: &str, trail: &[String]) {
        let asked = asked(&self.model, key);
        let writes = asked.is_some_and(|(a, _)| self.commits(a));
        let aim = asked.map(|(a, _)| self.model.aimed(a));
        let (colon, ranged) = (self.on_colon(), self.ranged().and_then(names));
        let sticky = self.model.rows.iter().any(|r| r.sticky);
        let (before, day) = (self.kept(), self.model.day_behind().is_some());
        self.keep_before(&before.0);
        self.clip.behind(&before.0);
        // The strokes before the last wait for it, and, like any key, let go
        // of the sticky tasks: a message names the rows left after them. A
        // count among them covers the rows of the key.
        let at = last_stroke(key).unwrap_or(0);
        keys(&mut self.model, &key[..at]);
        let (rows, runs) = (self.rows(&key[at..]), self.runs(asked));
        let made = self.made(&before.0[0]);
        let (was, listed) = (shown(&self.model), files_read(&self.model));
        let (closed, over) = claims::over(&self.model, asked.map(|(a, _)| a));
        self.board.take(&keys(&mut self.model, &key[at..]));
        screen(&self.model, self.model.width, self.model.height);
        self.open(&rows);
        let said = self.model.message.text();
        let name = format!("{key} {asked:?} said {said:?} after {trail:?}");
        let wrote = self.files();
        let unread = self.unread([&before.0, &wrote], &name);
        let seen: Vec<_> = rows.iter().flat_map(|&a| self.follow(a)).collect();
        let h = &self.model.hist;
        let top = self.steps.at(way_of(aim), [h.undo.len(), h.redo.len()]);
        let (shift, pairs) = pressed::moved(h, top, (&before.0, &wrote));
        let mut press = Press {
            said: Message::shown(&self.model.message),
            was: &was,
            listed: &listed,
            closed,
            over: &over,
            rows: &rows,
            seen: &seen,
            aim,
            runs,
            colon,
            ranged: ranged.as_deref(),
            today: self.model.today().date,
            name: &name,
            files: unread.as_ref().map_or([&before.0, &wrote], |l| [l, l]),
            moved: shift.each_ref().map(Vec::as_slice),
            pairs: &pairs,
        };
        let now = shown(&self.model);
        finished::name_finished(&mut press, &now);
        let files = [&before.0, &wrote];
        #[cfg(test)]
        press.seen();
        self.judge(&press, &now, files);
        #[cfg(test)]
        lies::gate(self, &press, (&now, files), key);
        match asked {
            Some((_, answer)) if dim(answer) => {
                let kept = self.dim_kept(&before, sticky, day);
                assert_eq!(kept, before, "dim {name}");
            }
            Some(_) if writes && !self.typing() => {
                let message = &self.model.message;
                let alert =
                    message.tone == Tone::Alert && message.text().is_some();
                assert!(alert || wrote != before.0, "lit {name}");
            }
            _ => {}
        }
        self.remember(made, &press, (asked, unread.is_none()));
        self.hold(&press, &now, [&before.0, &wrote]);
    }

    /// Follows the undo and redo stacks through the press, and keeps on the
    /// clipboard what it left there, with the dependents its lines hold, from
    /// the files it read and wrote (`files`); `now` the rows shown after it.
    fn hold(&mut self, press: &Press<'_>, now: &Rows, files: [&Files; 2]) {
        let hist = &self.model.hist;
        let stacks = [hist.undo.len(), hist.redo.len()];
        let heads = || heads(press, now, press.files);
        self.steps.push(press, (stacks, files), heads);
        let board = (&self.board, stacks);
        let [before, wrote] = files;
        self.clip =
            clip_held(take(&mut self.clip), press, (before, wrote), board);
    }

    /// Checks what `press` said: of its files before and after it (`files`),
    /// of the rows shown `now`, the undo and redo stacks and the clipboard,
    /// and that it wrote only on the lines it saw. It changes nothing, so
    /// the lie gate runs it again on each lie of the message.
    fn judge(&self, press: &Press<'_>, now: &Rows, files: [&Files; 2]) {
        let name = press.name;
        let written = self.named(press, now, files);
        let had = finished::finished(press, files);
        let seen = [press.seen, &had[..]].concat();
        echoes_held(press, now, &self.board);
        // a twin's switch is read off the switches alone: no filter asks
        assert!(self.model.scope().asked.is_empty(), "asked: {name}");
        twins::held(press, now, self.model.shows);
        claims::counts_held(press, &self.board, &self.clip);
        let hist = &self.model.hist;
        let stacks = [hist.undo.len(), hist.redo.len()];
        self.steps
            .held(press, (stacks, files), || heads(press, now, press.files));
        clip::unrestored_held(&self.clip, press, files);
        archived_as(now, press, &seen);
        let [before, wrote] = files;
        let moves = press.moves();
        let kept = || kept_lines(before, wrote, &seen, &written, !moves);
        assert!(press.history() || kept(), "wrote on lines not seen: {name}");
    }

    /// The command a key the hint `asked` of runs; for `.`, what it repeats;
    /// for the `<CR>` of a `:` line over the selection, `do` when it names
    /// it (`'<,'>do`), the one the checks count by.
    fn runs(&self, asked: Hint) -> Option<Command> {
        let m = &self.model;
        let ranged = self.ranged().map(|t| names(t).as_deref() == Some("do"));
        if let (Some((Action::Execute, _)), Some(done)) = (asked, ranged) {
            return done.then_some(Command::Do);
        }
        let answer = match (asked?, &m.again) {
            ((Action::Repeat, _), Some(a)) => {
                let count = claims::count(m, Some(Action::Repeat));
                m.answers_at(count)(a.action())
            }
            ((_, answer), _) => answer,
        };
        Some(answer.runs()?.0)
    }

    /// The lines a lit `key` acts on, as a file and a line of the list it
    /// reads: those of its rows; for `<CR>`, those of the key that opened
    /// the field. None once a reading changed the lines under the keys
    /// typed or the selection, but for a key that opens a field or a dim
    /// one, which runs on the rows as they are.
    fn rows(&self, key: &str) -> Vec<(usize, usize)> {
        if !self.opened.is_empty() {
            return self.opened.clone();
        }
        let m = &self.model;
        let Some((action, answer)) = asked(m, key) else {
            return Vec::new();
        };
        // A prompt right after a selection a reading ended is on no task.
        if m.lost.owed() == Owed::Selection && PromptKind::of(action).is_some()
        {
            return vec![NOWHERE];
        }
        let lost = !m.lost.is_none() && !opens_field(action) && !dim(answer);
        if lost || !writes_line(m.aimed(action)) {
            return Vec::new();
        }
        let rows = m.rows_of(claims::count(m, Some(action))).iter();
        rows.map(|r| line(r.place())).collect()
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
    fn named(
        &self,
        press: &Press<'_>,
        now: &Rows,
        [before, wrote]: [&Files; 2],
    ) -> Vec<Written> {
        let (said, name) = (&press.said, press.name);
        self.history_named(press, (now, [before, wrote]), said);
        // A moved task is the same line at the row it moved to.
        self.moved(press, (before, wrote), now);
        let mut paths = Vec::new();
        for c in &said.clauses {
            match (&c.name, &c.kind) {
                (Some(t), Kind::Waits(n, l)) => {
                    waits_on(press, now, (t, n, l));
                }
                (Some(t), Kind::Blocked(by)) => blocked(press, now, t, by),
                (_, Kind::Cycle(path)) => cycle_in(press, now, path),
                (_, Kind::Loop(path)) => {
                    paths.push(loop_in(press, now, path));
                }
                (_, kind) => {
                    assert!(kind.by() != By::Waits, "{kind:?}: {name}");
                }
            }
        }
        loops_said(press, &paths);
        if said.way.is_some() {
            return Vec::new();
        }
        let mut earlier = self.deleted(press, [before, wrote]);
        let from = said.clauses.iter().filter(|c| own(c, false) == At::Before);
        earlier.extend(from.filter_map(|c| c.name.clone()));
        assert!(
            earlier.iter().all(|n| self.acted_on(press, before, n)),
            "named a task the key did not act on: {name}"
        );
        let at = |n| line_named(n, now, press.files[1], name);
        let cut = said.named(Of::Dependents).map(|n| (at(n), Same::Unblocked));
        let put = said.named(Of::Relinked).map(|n| (at(n), Same::Relinked));
        let all = cut.chain(put);
        let followed = said.followed().map(|(n, id)| {
            let line = line_at(wrote, at(n)).unwrap_or_default();
            assert!(follows(line, &id), "not once dep:{id}: {name}");
            (at(n), Same::Followed)
        });
        let all = all.chain(followed);
        // A dependent stopped, named by its place now, loses its claim; a
        // task the key gave an id (`3 is id:t001`) gains it.
        let cut = said.clauses.iter().filter_map(|c| {
            // one named by its words a refused paste never wrote
            let n =
                c.name.as_ref().filter(|n| !matches!(n, Name::Words(_)))?;
            let same = if let Kind::Waits(_, Link::Stopped(h)) = &c.kind {
                self.stop_held(press, before, (n, at(n), h.as_deref()));
                Same::Cut
            } else if let Kind::Echo(Echo::Tag {
                tag: Tagged::Id(id, was),
                has: true,
                ..
            }) = &c.kind
            {
                Same::Id(id.clone(), was.clone(), press.today)
            } else {
                return None;
            };
            Some((at(n), same))
        });
        all.chain(cut).collect()
    }

    /// A task a message says moved or was reopened is the same line at the
    /// row it went to (`held_as`), and a reopened one a line the key wrote.
    /// An undo names a reopened task the other way: the row it left is of the
    /// list now, the one it went back to of the list before. No two tasks of
    /// a write went to one line.
    fn moved(
        &self,
        press: &Press<'_>,
        (before, wrote): (&Files, &Files),
        now: &Rows,
    ) {
        let (said, name) = (&press.said, press.name);
        let undo = press.aim == Some(Action::Undo);
        let mut went = Vec::new();
        for m in said.moves() {
            let reopened = m.via == Via::Reopened;
            // a move key says `moved to`, its undo `moved back from`, and
            // its redo `moved to` again (`Msg::turn_names` on each)
            let back = m.via == Via::Back;
            assert!(reopened || back == undo, "{:?}: {name}", m.via);
            let flip = reopened && undo;
            let (was, here) = if flip {
                (&m.to, &m.from)
            } else {
                (&m.from, &m.to)
            };
            assert!(
                !reopened || !matches!(here, Name::Id(_)),
                "{here:?}: {name}"
            );
            let (files, at) = self.stood(press, before, was);
            let here = line_named(here, now, wrote, name);
            assert!(
                held_as(reopened, flip, [(files, at), (wrote, here)]),
                "moved to a row of another line: {name}"
            );
            assert!(
                !reopened || press.rewrote((before, wrote), here),
                "reopened a line the key did not write: {name}"
            );
            went.push(here);
        }
        let archived = said.named(Of::ArchivedTo);
        went.extend(archived.map(|n| line_named(n, now, wrote, name)));
        let tasks = went.len();
        went.sort_unstable();
        went.dedup();
        assert_eq!(went.len(), tasks, "two tasks went to one line: {name}");
    }

    /// The line the task `n` stood on before the key, and the files it is
    /// a line of: the line of a row of the list before it, of the files
    /// that list read (`listed`), or for a task no row shows, a line of the
    /// file as the key read it (`before`) that no row, followed, stands on.
    fn stood<'f>(
        &self,
        press: &Press<'f>,
        before: &'f Files,
        n: &Name,
    ) -> (&'f Files, (usize, usize)) {
        let (was, name) = (press.was, press.name);
        if n.row().is_some() {
            return (press.listed, line_named(n, was, press.listed, name));
        }
        let read: Vec<_> =
            was.values().flat_map(|&at| self.follow(at)).collect();
        (before, unshown(n, &read, before, name))
    }

    /// A task `n` said stopped, now on the line `at`, names the claim
    /// (`holder`) of the line the write read for it: the line before the key
    /// that is `at` after it, or else the one a reopen (`5 reopened as 5`)
    /// moved from another file; a line the key put in, with neither, names
    /// none.
    fn stop_held(
        &self,
        press: &Press<'_>,
        before: &Files,
        (n, at, holder): (&Name, Spot, Option<&str>),
    ) {
        let back = press.back(at).map(|b| (before, b));
        let mut moved = press.said.moves().filter(|m| m.to == *n);
        let from = || moved.next().map(|m| self.stood(press, before, &m.from));
        let held = back.or_else(from).map_or_else(
            || holder.is_none(),
            |(f, b)| line_at(f, b).is_some_and(|l| claimed_by(holder, l)),
        );
        assert!(held, "{n:?} was not claimed by {holder:?}: {}", press.name);
    }

    /// Whether the key acted on the task `n` (see `stood`): a row of its
    /// own, or a line on disk it acts on.
    fn acted_on(&self, press: &Press<'_>, before: &Files, n: &Name) -> bool {
        let (_, at) = self.stood(press, before, n);
        let on = if n.row().is_some() {
            press.rows
        } else {
            press.seen
        };
        on.contains(&at)
    }

    /// Every task a message names by its place (see `named_places`) is a
    /// row, of the list shown now or of the one before the key, and, unless
    /// its clause says the key left the task as it was, a line the write
    /// changed on disk, or one a paste that wrote left alone (`changed
    /// since`): a key that is no undo or redo and wrote nothing changed
    /// none. A task a clause says the key left as it was is a row the key
    /// acted on, of the list before the key or, for a key that wrote
    /// nothing, of the list it read and shows now (see [`acted_on`]). For a
    /// press of a file
    /// that changed behind the list, the tasks it unblocked or relinked are
    /// rows of the list it left, and the row a task moved or was reopened
    /// from is one of the list before the key.
    fn history_named(
        &self,
        press: &Press<'_>,
        (now, [before, after]): (&Rows, [&Files; 2]),
        body: &Message,
    ) {
        let idle = !press.history() && before == after;
        assert!(
            before != after || body.moves().next().is_none(),
            "moved, but wrote nothing: {}",
            press.name
        );
        self.claims_held(press, now, body);
        // The dependents stand where the list last read them: the rows of
        // the list now, taken back over the key.
        let back = |(&n, &at)| Some((n, press.back(at)?));
        let read_now: Rows = now.iter().filter_map(back).collect();
        let read = self.read();
        let undo = press.aim == Some(Action::Undo);
        for (n, c, at) in named_places(body, undo) {
            let said = c.kind.said();
            // a row of the list before is a line of `before`, any other a
            // line of `after` (a row a move put holds whichever it reads)
            let lists = at.lists(now, press.was);
            let rows: Vec<_> =
                lists.iter().filter_map(|r| r.get(&n).copied()).collect();
            assert!(!rows.is_empty(), "no row {n}: {}", press.name);
            let was = at == At::Before;
            let changed = |&r| self.wrote_on(press, (before, after), (r, was));
            let moved = rows.iter().any(changed);
            let did = press.did(body, (n, said), (&rows, moved));
            assert!(
                matches!(said, Said::Already | Said::Kept) || (!idle && did),
                "{n} unchanged: {}",
                press.name
            );
            let lists = at.lists(&read_now, press.was);
            let spots: Vec<_> =
                lists.iter().filter_map(|r| r.get(&n).copied()).collect();
            let mut links = self.clip.of(c.of.as_deref());
            let outside =
                links.any(|l| spots.iter().any(|&at| l.changed_since(at)));
            let held = said_held(said, moved, outside);
            assert!(held, "{n} said {said:?}: {}", press.name);
            // A key that wrote nothing names its rows by the list shown
            // now; any other, by its row as above, taken back over the key
            // to the line it read. A list read since the key is one of the
            // lines on disk.
            let on = if idle && read { press.seen } else { press.rows };
            let acted = |at: &Spot| acted_on(&c.kind, before, *at, on);
            let acted = if idle {
                now.get(&n).is_some_and(acted)
            } else {
                spots.iter().any(acted)
            };
            assert!(
                said != Said::Already || acted,
                "{n} not acted on: {}",
                press.name
            );
        }
        said_of_lines(press, (now, before, after), &self.clip, body);
    }

    /// Whether the key changed the line of `row`, a row of the list before
    /// it (`was`, see `wrote_row`) or of the list now ([`Press::rewrote`]).
    fn wrote_on(
        &self,
        press: &Press<'_>,
        files: (&Files, &Files),
        (row, was): (Spot, bool),
    ) -> bool {
        if was {
            self.wrote_row(press, files, row)
        } else {
            press.rewrote(files, row)
        }
    }

    /// Whether the key changed the line on disk of the row at `row` of the
    /// list before it: the line, followed, or, for one another writer
    /// changed, took or twinned while the list had not read it, any line of
    /// its file with the words the list read.
    fn wrote_row(
        &self,
        press: &Press<'_>,
        (before, after): (&Files, &Files),
        row: (usize, usize),
    ) -> bool {
        let lines = self.follow(row);
        if !lines.is_empty() {
            return lines
                .into_iter()
                .any(|l| touched(press.moved, before, after, Some(l)));
        }
        let text = line_at(press.listed, row);
        let lines = before[row.0].split(|b| *b == b'\n').enumerate();
        let mut twins = lines.filter(|(_, l)| Some(*l) == text);
        twins.any(|(i, _)| {
            touched(press.moved, before, after, Some((row.0, i)))
        })
    }

    /// Every note of a claim in `body` is true of the lines of its task, as
    /// `Claim::true_of` reads them, an undo's and a redo's too, and the task
    /// is one the key acted on. The product names a task the write deleted
    /// by its row before the key (the line it stood on, followed), any other
    /// by its row now; a task no row shows is named by its line (`line N`).
    /// `now yours` follows a note of a claim and nothing else.
    fn claims_held(&self, press: &Press<'_>, now: &Rows, body: &Message) {
        let files = (press.files[0], press.files[1]);
        let mut notes = body.clauses.iter().peekable();
        while let Some(clause) = notes.next() {
            let (name, kind) = (press.name, &clause.kind);
            assert!(
                !matches!(kind, Kind::Yours),
                "now yours follows no claim note: {name}"
            );
            if let Some(reopen) = Reopen::of(clause, &mut notes) {
                Self::back_held(press, (files.1, now), &reopen);
                continue;
            }
            let (Some(task), Kind::Claim { how, holder }) =
                (&clause.name, kind)
            else {
                assert!(kind.by() != By::Claim, "{kind:?}: {name}");
                continue;
            };
            let mut claim =
                Claim::of(press, (now, files), body, (task, *how, holder));
            claim.yours =
                notes.next_if(|c| matches!(c.kind, Kind::Yours)).is_some();
            claim.gone = claim.gone || self.left_blank(press, files.1, &claim);
            let held = Self::claim_held(press, files, &claim);
            assert!(held, "{kind:?} not held: {name}");
            let acted = self.claim_acted(press, files, &claim);
            assert!(acted, "{kind:?} not acted on: {name}");
        }
    }

    /// A reopened task says whose claim it is back to, by its line after the
    /// key; one a stop cut says none. An undo puts the task back done, and
    /// says nothing of it.
    fn back_held(
        press: &Press<'_>,
        (after, now): (&Files, &Rows),
        reopen: &Reopen<'_>,
    ) {
        if press.aim == Some(Action::Undo) {
            let (now, name) = (&reopen.now, press.name);
            assert_eq!(reopen.back, None, "{now:?} reopened, undone: {name}");
            return;
        }
        let held = line_of(reopen.now, now).map(|at| Held::at(after, at));
        let said = held.as_ref().and_then(back_to);
        let name = press.name;
        let task = reopen.now;
        assert_eq!(said.as_ref(), reopen.back, "{task:?} reopened: {name}");
    }

    /// Whether the line the task of `claim` stood on before the key is blank
    /// after it, for a key that is no undo, or for one whose body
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
        // A line the write took out of the file left it too: a redo onto a
        // file whose blank line another writer filled takes the line away.
        let blank = |&(file, at): &(usize, usize)| {
            let line = after[file].split(|b| *b == b'\n').nth(at);
            let out = file == 0 && press.moved[0].get(at) == Some(&None);
            out || line.is_some_and(<[u8]>::is_empty)
        };
        let named = press.aim != Some(Action::Undo) || claim.left;
        let sent = |&at: &Spot| archived::sent(press, press.files[0], at);
        named && !to.is_empty() && to.iter().all(blank) && !to.iter().any(sent)
    }

    /// Whether the note of `claim` is true of the line of its task before
    /// the key and after it; a task the key deleted holds no line after.
    fn claim_held(
        press: &Press<'_>,
        (before, after): (&Files, &Files),
        claim: &Claim<'_>,
    ) -> bool {
        let held = |l| Held::at(before, l);
        if claim.gone {
            let was = claim.row.and_then(|n| press.was.get(&n));
            let then = |&at| Held::at(press.listed, at);
            return was.is_some_and(|at| {
                claim.true_of([&then(at), &Held::default()])
            });
        }
        let later = claim
            .after
            .map_or_else(Held::default, |at| Held::at(after, at));
        let holds = |at| claim.true_of([&held(at), &later]);
        match claim.before {
            Some(at) => holds(at),
            None => (claim.sent.iter().flatten())
                .any(|h| claim.true_of([h, &later])),
        }
    }

    /// Whether the task of `claim` is one the key acted on: a task the key
    /// deleted by its row before the key; any other by its line, the one
    /// its row stands on after the key, for a key that is no move (a move
    /// says only that it moved); for an undo or a redo, a row or a line it
    /// wrote (`files`, before and after).
    fn claim_acted(
        &self,
        press: &Press<'_>,
        files: (&Files, &Files),
        claim: &Claim<'_>,
    ) -> bool {
        let wrote = |at| touched(press.moved, files.0, files.1, Some(at));
        if claim.gone {
            let was = claim.row.and_then(|n| press.was.get(&n)).copied();
            return match was {
                Some(row) if press.history() => {
                    self.wrote_row(press, files, row)
                }
                Some(row) => press.rows.contains(&row),
                None => false,
            };
        }
        let Some(at) = claim.before else {
            return claim.sent.is_some();
        };
        if press.history() {
            return wrote(at);
        }
        !press.moves() && press.seen.contains(&at)
    }

    /// Whether the list has the keys: no field or line open, no other
    /// pane focused.
    fn list(&self) -> bool {
        matches!(self.model.key_mode(), Mode::Normal | Mode::Visual)
    }

    /// A field the key left open keeps the lines the key was to write on.
    fn open(&mut self, seen: &[(usize, usize)]) {
        let lines = if self.typing() { seen } else { &[] };
        self.opened = lines.to_vec();
    }

    /// Whether a field, a prompt or a line has the keys.
    fn typing(&self) -> bool {
        matches!(self.model.keys_to(), Keys::Field | Keys::Line)
    }

    /// Whether the `:` line has the keys, not a prompt or the search.
    fn on_colon(&self) -> bool {
        let kind = self.model.line.as_ref().map(|l| &l.kind);
        matches!(kind, Some(LineKind::Command))
    }

    /// What the `:` line holds after the range of the selection, `'<,'>`,
    /// when it has the keys and starts with it.
    fn ranged(&self) -> Option<&str> {
        let line = self.model.line.as_ref().filter(|_| self.on_colon());
        line.and_then(|l| split_line(l.field.text()))
    }

    /// What a dim key kept, less what the timer or the day changes. `before`
    /// is what it kept before the key, `sticky` whether a row was sticky
    /// then, and `day` whether the key was the first of a new day.
    fn dim_kept(&self, before: &Kept, sticky: bool, day: bool) -> Kept {
        let mut kept = self.kept();
        // Like any key, a dim one lets go of the sticky tasks as the
        // timer would: the focus then leaves a panel that has
        // nothing to show for the list.
        let let_go = sticky && !self.model.rows.iter().any(|r| r.sticky);
        if let_go && kept.6 == Mode::Normal {
            kept.6 = before.6;
        }
        // The first key of a new day derives the list again: only
        // the serial may move, not the files, rows, mode or cursor.
        if day {
            kept.1 = before.1;
        }
        kept
    }

    /// The files, the list held, the undo steps, whether the window of `t`
    /// is open, the selection, what `.` repeats and the mode.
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

/// The line of a task: a file and a line number.
type Spot = (usize, usize);

/// Whether a prompt's first `<CR>` refuses, with whether the prompt opened
/// before the list read the edit, when that is known (see [`fill`]).
type Refuses = Option<(bool, bool)>;

/// Lines, each by its file and its index.
type Lines = Vec<(usize, usize)>;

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
/// its hint says over the count it carries (`29T`: the hint once `29` is
/// typed); `None` when it runs no action. A field whose commit was refused
/// takes the keys that leave it as a cancel, whatever they are bound to.
fn asked(model: &Model, key: &str) -> Hint {
    let strokes = parse_keys(key, None).ok()?;
    let Some(Outcome::Matched { action, count }) = fed(model, &strokes) else {
        return None;
    };
    let leaves = strokes.last().is_some_and(|&s| model.escapes_refused(s));
    let action = if leaves { Action::Cancel } else { action };
    Some((action, model.answers_at(count)(action)))
}

/// What the list's own matcher makes of `strokes` at the last.
fn fed(model: &Model, strokes: &[Stroke]) -> Option<Outcome> {
    let mut matcher = model.matchers.get(&model.key_mode())?.clone();
    strokes.iter().map(|&s| matcher.feed(s).outcome).last()
}

/// The length of the first of the keys `key` is, when the matcher of the
/// mode stops waiting before its last stroke: it runs an action, or drops
/// the keys pending.
fn first_key(model: &Model, key: &str) -> Option<usize> {
    let all = parse_keys(key, None).ok()?;
    (1..key.len()).find(|&at| {
        let head = key.get(..at).and_then(|h| parse_keys(h, None).ok());
        head.is_some_and(|h| {
            all.starts_with(&h)
                && fed(model, &h).is_some_and(|o| o != Outcome::Pending)
        })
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

/// A minute tick, its reading done at once.
fn minute(model: &mut Model) {
    let msg = load_of(model.update(Msg::Minute)).read();
    model.update(msg);
}

/// Whether a press kept every line of `before` but the `seen` ones (a file
/// and a line each): all still there, in their order, and, `in_place`
/// when it moves no line and keeps their number, each where it was. Lines
/// it adds may go anywhere. A `written` line, a dependent the press says it
/// unblocked or relinked (by its line after the write), may change in its
/// `dep:` but nowhere else; one it says it stopped, in its claim tags; one
/// two clauses name, as each says.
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
            let mut said = written.iter().filter(|(at, _)| *at == (file, j));
            now == line
                || said.clone().next().is_some()
                    && said.all(|(_, same)| same.holds(now, line))
        };
        if in_place && was.len() == now.len() {
            others.all(|(i, line)| same(line, (i, now[i])))
        } else {
            let mut rest = now.iter().map(|l| &l[..]).enumerate();
            others.all(|(_, line)| rest.any(|l| same(line, l)))
        }
    })
}

/// The command the words `typed` on the `:` line name: the full name of
/// the first, by the name of the inline command it runs (`rm` names `del`).
pub(super) fn names(typed: &str) -> Option<String> {
    let first = full_name(split_words(typed)?.first()?).ok()?;
    Some(inline_command(&first).map_or(first, str::to_owned))
}

/// The files as the list read them.
fn files_read(model: &Model) -> Files {
    [model.snap.todo().to_bytes(), model.snap.done().to_bytes()]
}

/// The file and line of each row shown, by its place.
fn shown(model: &Model) -> Rows {
    let rows = model.rows.iter().enumerate();
    rows.map(|(i, r)| (model.place(i), line(r.place())))
        .collect()
}

/// Whether the lines `then` and `now` are the same task: the same bytes, or
/// for a reopening the same words, `then` done and `now` open (the other way
/// for an undo, `back`).
fn held_as(
    reopened: bool,
    back: bool,
    [then, now]: [(&Files, Spot); 2],
) -> bool {
    let line = |(files, at)| line_at(files, at);
    if !reopened {
        return line(then) == line(now);
    }
    let text = |l| line(l).map(|l| Line::parse(l).text());
    let done = |(files, at)| done_of(files, at) == Some(true);
    text(then) == text(now) && done(then) != back && done(now) == back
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
    /// The list a row is of when the press is an `undo`: it turns the rows
    /// of a delete, a move and a reopening round (`turned`).
    fn seen(self, undo: bool, turned: bool) -> Self {
        match self {
            Self::Before if undo => Self::After,
            Self::After if undo && turned => Self::Before,
            Self::Before | Self::After | Self::Placed => self,
        }
    }

    /// The lists a row of this kind may be of.
    fn lists<'a>(self, now: &'a Rows, was: &'a Rows) -> Vec<&'a Rows> {
        match self {
            Self::Before => vec![was],
            Self::After => vec![now],
            Self::Placed => vec![now, was],
        }
    }
}

/// The task `archived to done.txt as N` names (its row, `done:N`, or the
/// `id:` that finds it alone when no row shows it) is on a line of the done
/// file the key wrote on: one not as it was in `files` (before, after), or a
/// line `seen` (a finished move may write the same bytes over its copy).
fn archived_as(now: &Rows, press: &Press<'_>, seen: &[(usize, usize)]) {
    let files = (press.files[0], press.files[1]);
    let wrote_on = |at| press.rewrote(files, at) || seen.contains(&at);
    let said = press.name;
    for name in press.said.named(Of::ArchivedTo) {
        let at = line_named(name, now, files.1, said);
        let shown =
            matches!(name, Name::Id(_)) && now.values().any(|r| *r == at);
        assert!(!shown, "archived as {name:?}, a row: {said}");
        assert!(
            at.0 == 1 && wrote_on(at),
            "{at:?} is not the line the key archived to: {said}"
        );
    }
}

/// The tasks the clauses of `body` name by their place: the first number of
/// a clause (`N`, `task N`; not a line, `line N`, or a count, `N task` or
/// `N tasks`), the tasks after `unblocked `, `relinked `, ` moved to ` and
/// ` reopened as ` and ` moved back from `. Each with what its clause says
/// of the task, and the list its row is of: as a press that writes names
/// them, but an `undo` turns the rows of a delete, a move and a reopening
/// round, the list before for the list after.
fn named_places(body: &Message, undo: bool) -> Vec<(usize, &Clause, At)> {
    body.clauses.iter().flat_map(|c| places(c, undo)).collect()
}

/// The places `named_places` finds in a clause.
fn places(c: &Clause, undo: bool) -> Vec<(usize, &Clause, At)> {
    if checked_alone(&c.kind) {
        return Vec::new();
    }
    let turned = c.kind.turned();
    let side = |at: At| at.seen(undo, turned);
    let own = own(c, undo);
    let (rows, list) = listed(&c.kind, side).unwrap_or((Vec::new(), own));
    let named = rows.into_iter().map(|n| (n, c, list));
    let first = c.name.as_ref().and_then(Name::row);
    named.chain(first.map(|n| (n, c, own))).collect()
}

/// Whether a clause of `kind` is checked by its own arm alone, and by no
/// reading of the places it names: `claims_held` checks a note of a claim,
/// `loop_in` one of a loop.
fn checked_alone(kind: &Kind) -> bool {
    matches!(kind, Kind::Claim { .. } | Kind::Loop(_))
}

/// The list the first task of `c` is a row of, in an undo or not.
fn own(c: &Clause, undo: bool) -> At {
    let turned = c.kind.turned();
    // The task an undo takes out was a row of the list before it.
    if undo && matches!(c.kind, Kind::Added { .. }) {
        return At::Before;
    }
    (if turned { At::Before } else { At::After }).seen(undo, turned)
}

/// The rows a clause names besides its first, and the list they are of.
fn listed(kind: &Kind, side: impl Fn(At) -> At) -> Option<(Vec<usize>, At)> {
    if let Kind::Names(Of::Dependents | Of::Relinked, names) = kind {
        return Some((dependents(names), At::After));
    }
    let Kind::Moved(m) = kind else {
        return None;
    };
    let reopened = m.via == Via::Reopened;
    let list = if reopened {
        side(At::After)
    } else {
        At::Placed
    };
    Some((m.named().and_then(Name::row).into_iter().collect(), list))
}

/// The rows a list of dependents names, each once.
fn dependents(names: &[Name]) -> Vec<usize> {
    let rows: Vec<_> = names.iter().filter_map(Name::row).collect();
    let mut once = rows.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), rows.len(), "{names:?} names a task twice");
    rows
}

/// The `id:` of the line at `(file, at)`.
fn id_at(files: &Files, (file, at): (usize, usize)) -> Option<String> {
    let line = Line::parse(files[file].split(|b| *b == b'\n').nth(at)?);
    Some(String::from_utf8_lossy(line.tags().id?).into_owned())
}

/// The line of todo.txt that carries `id:` with the value `id`.
fn in_todo(files: &Files, id: &str) -> Option<(usize, usize)> {
    let mut lines = files[0].split(|b| *b == b'\n');
    Some((0, lines.position(|l| has_id(l, id))?))
}

/// Whether the line carries `id:` with the value `id`, as the core parses it.
fn has_id(line: &[u8], id: &str) -> bool {
    Line::parse(line).tags().id == Some(id.as_bytes())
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
/// tasks, add `AGAIN`, when `DEPENDENTS_TOP`, add `DEPENDENTS` to the
/// lines a byte may pick, and when `RECURRING_TOP` with the archived tasks,
/// `RECURRING`. The second, modulo 7 and capped at the
/// bytes left, is how many bytes follow it, each picking a line of the file.
/// Each byte after those is a key; one at `0xF0` and above is, while the
/// list is shown, a rewrite instead, its low bits picking which (see
/// `rewrite`, `behind`): the next byte picks the line, the two after it the
/// count and the key pressed then. One in `AFTER` is the same with an undo
/// or a redo pressed then, and one byte after it; one of `SHIFT`,
/// `DONE_SHIFT` or `REIDS` too. One
/// in `COLON` is, while the list is shown, a `:` command instead (see
/// `colon`): the next byte picks its row. One in `DEP` is `:dep` or
/// `:undep` between two rows the next two bytes pick, `PAIR` `:do` of
/// both. `OPENER` is a count,
/// an outside edit and a prompt on the count's tasks; `AMID` an edit while
/// a field or prompt is open. `MINUTE` and `DAY` are the clock moving
/// instead; `CLIP` another program's text on the clipboard, the next byte
/// picking it; `DUE` and
/// `UNOWN` press `gD`, and `gT` for `owner:agent2`; `BARE` writes `x`
/// behind, `TAGS_BEHIND` `dep:b`, and `DEP_ONLY` retypes the task as
/// `Z dep:b`; `GO` presses `go`.
///
/// # Panics
///
/// When a key does not do what its hint said. After its message the panic
/// says, from a quiet replay that keeps the files before each key, the
/// list as the check left it; a passing run keeps none.
pub fn hints_property(data: &[u8]) {
    failed::said(data);
}

/// A run of [`hints_property`], its list keeping the files before each key
/// when it `keeps`: the panic when a check fails, after which a list that
/// keeps says its dump.
#[expect(clippy::print_stderr, reason = "a failed check says the list")]
fn hints_run(data: &[u8], keeps: bool) -> Result<(), Box<dyn Any + Send>> {
    let [setup, lines, rest @ ..] = data else {
        return Ok(());
    };
    let lines = usize::from(*lines % 7).min(rest.len());
    let (picked, steps) = rest.split_at(lines);
    let more: &[&str] = match setup >> 5 {
        DEPENDENTS_TOP => &DEPENDENTS,
        RECURRING_TOP if setup & 2 != 0 => &[RECURRING],
        _ => &[],
    };
    let pool: Vec<&str> = LINES.iter().chain(more).copied().collect();
    let todo = picked.iter().fold(String::new(), |all, b| {
        all + pool[usize::from(*b) % pool.len()] + "\n"
    });
    let mut side = Side::new(todo.as_bytes(), *setup);
    side.before_key = keeps.then(|| side.files());
    let mut trail = vec![format!("{todo:?} {setup}")];
    catch_unwind(AssertUnwindSafe(|| {
        let mut bytes = steps.iter().copied();
        while let Some(op) = bytes.next() {
            step(&mut side, op, &mut bytes, &mut trail);
        }
    }))
    .inspect_err(|_| {
        if let Some(before) = &side.before_key {
            eprintln!("{}", side.dump(&trail, before));
        }
    })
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
    } else if op == CLIP {
        let text =
            FOREIGN[usize::from(bytes.next().unwrap_or(0)) % FOREIGN.len()];
        trail.push(format!("clipboard {text:?}"));
        side.board.set(text);
        side.clip = Clip::default();
    } else if let Some(tag) = tag_of(op) {
        let at = usize::from(bytes.next().unwrap_or(0));
        trail.push(format!("{tag} behind {at}"));
        tag_behind(side, (at, tag), trail);
    } else if !side.list() {
        key_step(side, op, trail);
    } else if colon::is(op) {
        colon::run(side, op, bytes, trail);
    } else if rewrites(op) {
        rewriting(side, op, bytes, trail);
    } else {
        key_step(side, op, trail);
    }
}

/// Presses the key `op` picks and, if it opened a field, types what follows
/// it; otherwise that text goes to the list as keys, each checked. The
/// `<CR>` that ends the field, typed here or by a later step, is checked
/// against the lines of the key that opened it.
fn key_step(side: &mut Side, op: u8, trail: &mut Vec<String>) {
    let typed = (op == RETYPE).then(|| retyped(side)).flatten();
    let (key, then) = match op {
        DUE => ("gD", ""),
        BARE => bare_behind(side, "x", trail),
        TAGS_BEHIND => bare_behind(side, "dep:b", trail),
        DEP_ONLY => ("cc", "Z dep:b"),
        UNOWN => UNOWNED,
        HIDE => (":", "set hidden_tasks=later,blocked"),
        GO => ("go", ""),
        remembered::GV => ("gv", ""),
        RETYPE if typed.is_some() => ("Go", typed.as_deref().unwrap_or("")),
        _ if STARTS.contains(&op) => [("a", START), ("gt", &START[1..])]
            [usize::from(op - STARTS.start())],
        _ => KEYS[usize::from(op) % KEYS.len()],
    };
    trail.push(key.to_owned());
    side.checked(key, trail);
    if side.typing() || then.is_empty() {
        fill(side, then, (None, None), trail);
    } else {
        trail.push(then.to_owned());
        side.checked(then, trail);
    }
}

/// Checks that the prompt of `kind` filled with `word` wrote each line it
/// was to write on (`opened`) that it changes, from the files `before` it to
/// those `after`; a start that would start a blocked line (one it changes)
/// is refused, and writes none.
fn wrote_each(
    (kind, word): (PromptKind, &str),
    opened: &[(usize, usize)],
    [before, after]: [&Files; 2],
    trail: &[String],
) {
    let blocked = |at: &_| {
        let line = line_at(before, *at).unwrap_or_default();
        waits::blocked_at(before, *at) && changes(kind, word, line)
    };
    let refused = word == &START[1..] && opened.iter().any(blocked);
    for &at in opened {
        let was = line_at(before, at).unwrap_or_default();
        let wrote = line_at(after, at) != Some(was);
        let held = if refused {
            !wrote
        } else {
            wrote || !changes(kind, word, was)
        };
        assert!(held, "{word} on {at:?} wrote {wrote}: {trail:?}");
    }
}

/// Whether the prompt of `kind` filled with `word` changes `line`: a due
/// date on a task not done, a tag on a line without it, a tag taken off one
/// with it; none on a bare `x`, which a word after would mark done.
fn changes(kind: PromptKind, word: &str, line: &[u8]) -> bool {
    if line == b"x" {
        return false;
    }
    let has =
        |word: &str| line.split(|b| *b == b' ').any(|w| w == word.as_bytes());
    match kind {
        PromptKind::SetDue => {
            !has(&format!("due:{word}")) && !line.starts_with(b"x ")
        }
        PromptKind::RemoveTag => has(word),
        PromptKind::AddTag => !has(word),
    }
}

/// Types `then` into the field a key opened, if one is open, and ends it:
/// the `<CR>` is checked against `side.opened`, the lines the key was to
/// write on, and against `refuses`, whether the first one refuses, when
/// that is known with whether the prompt opened before the list read the
/// edit. A prompt that writes on no line refuses both; when it opened
/// first, its `<Esc>` leaves no refusal behind. `between` is an outside
/// edit read after a refused first `<CR>` (see [`behind::Amid`]).
fn fill(
    side: &mut Side,
    then: &str,
    (refuses, between): (Refuses, Option<behind::Amid>),
    trail: &mut Vec<String>,
) {
    if !then.is_empty() && side.typing() {
        trail.push(format!("{then}<CR>"));
        keys(&mut side.model, then);
        // A field that adds a task writes none of `opened`. The prompt
        // writes the whole of its text, keys typed into it before `then`
        // too.
        let typed = side.model.line.as_ref().map(|l| l.field.text());
        let typed = typed.map(|t| t.trim_matches(is_sep).to_owned());
        let kind = side.model.prompt().map(|p| p.kind).zip(typed);
        let (before, opened) = commit(side, (refuses, between), trail);
        if let Some((kind, word)) = kind.filter(|_| !side.typing()) {
            let files = [&before, &side.files()];
            wrote_each((kind, &word), &opened, files, trail);
        }
    }
    if !side.typing() {
        side.opened.clear();
    }
}

/// Presses `<CR>` in the open prompt, and a second when the first left it
/// open, each checked as [`fill`] says: the second refuses only when it
/// writes on no line, or as the first would after the edit `between`.
/// Tells the files before the last and the lines it was to write on.
fn commit(
    side: &mut Side,
    (refuses, between): (Refuses, Option<behind::Amid>),
    trail: &mut Vec<String>,
) -> (Files, Lines) {
    let first = refuses.map(|(refuses, _)| refuses);
    let mut last = (side.files(), side.opened.clone());
    // `<CR>` in the field's completion popup takes a choice that changes
    // the word and writes nothing: the next one is the first that commits.
    // One whose choice is the word already typed closes the popup and saves.
    if side.model.popup().is_some() && !side.model.accepts_nothing() {
        side.checked("<CR>", trail);
        trail.push("<CR>".to_owned());
    }
    enter(side, first, &last.1, trail);
    // A `<CR>` that was refused leaves the prompt open: the next one
    // writes, or is refused again.
    if side.typing() {
        let mut again = first.map(|_| false);
        if let Some(edit) = between {
            again = Some(edit.make(side, trail));
            last = (side.files(), side.opened.clone());
        }
        trail.push("<CR>".to_owned());
        enter(side, again, &last.1, trail);
    }
    let nowhere = last.1 == [NOWHERE];
    if nowhere && refuses.is_some_and(|(_, first)| first) {
        trail.push("<Esc>".to_owned());
        keys(&mut side.model, "<Esc>");
    }
    last
}

/// Presses `<CR>` in the open prompt, which is to write on `opened` and,
/// when `refuses` is known, to refuse as it says, or when it writes on no
/// line, which leaves the prompt open.
fn enter(
    side: &mut Side,
    refuses: Option<bool>,
    opened: &[(usize, usize)],
    trail: &[String],
) {
    side.checked("<CR>", trail);
    let Some(refuses) = refuses else {
        return;
    };
    let stays = refuses || opened == [NOWHERE];
    let looked = side.model.message.said() == [notice(Notice::Refused).into()];
    assert_eq!(looked, stays, "<CR>: {trail:?}");
    assert!(!stays || side.typing(), "{trail:?}");
}

/// Whether the line `at` of `before` is one of the rows `on` a key acted
/// on, or, for a task a clause of `kind` says the key would have left
/// empty, one that waits for such a row.
fn acted_on(kind: &Kind, before: &Files, at: Spot, on: &[Spot]) -> bool {
    on.contains(&at) || *kind == Kind::Emptied && waits_on_one(before, at, on)
}

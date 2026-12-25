//! The outside edits of the `hints` fuzz: another writer changes the file
//! between a count and the key pressed after it.

use std::{cmp::Ordering, fs};

use lsty_core::{
    errs::{Nr, Source},
    lineid::fuzzing::lcs,
};

use super::{
    AFTER, AMID, AMIDST, DONE_SHIFT, LINES, Matcher, Model, NOWHERE, OPENER,
    OPENERS, Owed, Place, REIDS, REWRITE, Row, SHIFT, STALE, Side, asked, dim,
    fill, keys, line, reload,
};

/// Changes the todo file in `dir` as another writer would: a line `arg`
/// picks gets more text, goes, or gets a twin next to it or, with bit 3,
/// at the end of the file, or a line comes first or, with bit 3, before
/// it; for a `SHIFT` or `REIDS` byte its `id:` goes to another line, as
/// [`Reid`] says, when it can (else it gets more text). Tells where each
/// line went: none when it
/// changed, went or got a twin, or a twin of it went; where a row held
/// there may go, as the list itself follows a sticky row, not a rule of
/// its own: the line the diff puts it on (an edited line in its place),
/// any line with its very bytes, or the line that took its `id:`; what
/// became of each task, as the edit made it; and the lines before the edit
/// and after it. A `DONE_SHIFT` byte moves the `id:` so in the done file,
/// else gives the line a twin at its end, so that no done line moves, and
/// the todo file stays as it was.
fn rewrite(side: &mut Side, op: u8, arg: usize) -> Rewrite {
    if DONE_SHIFT.contains(&op) {
        return in_done(side, arg);
    }
    outside(side, "todo.txt", |lines| {
        let n = lines.len();
        let at = arg % n.max(1);
        let matches = op >= REWRITE && op & 8 != 0;
        let before = lines.clone();
        // a line given an id is edit 6; one no id could go to gets more text
        let reid =
            Reid::of(op).map(|how| if how.make(lines, arg) { 6 } else { 0 });
        let op = match (op % 4, reid) {
            _ if at >= n => 3,
            (_, Some(reid)) => reid,
            (3, _) if matches => 4,
            (2, _) if matches => 5,
            (op, _) => op,
        };
        edit(lines, op, at, (arg, matches));
        Rewrite {
            moved: went([&before, lines], op, at),
            held: [Some(held(&before, lines, op)), None],
            tasks: tasks([&before, lines], op, at),
            before,
            after: lines.clone(),
        }
    })
}

/// The `DONE_SHIFT` edit of [`rewrite`] at the done line `arg` picks: a
/// row held on the done file goes as [`held`] has it, the todo file stays.
fn in_done(side: &mut Side, arg: usize) -> Rewrite {
    let done = outside(side, "done.txt", |lines| {
        let at = arg % lines.len().max(1);
        let before = lines.clone();
        if at < lines.len() && !Reid::Shift.make(lines, arg) {
            edit(lines, 4, at, (arg, false));
        }
        // a shift moves an id as edit 6; a twin at the end moves no line
        held(&before, lines, 6)
    });
    let lines = side.lines("todo.txt");
    let same: Wents = (0..lines.len()).map(|i| vec![i]).collect();
    Rewrite {
        moved: same,
        held: [None, Some(done)],
        tasks: (0..lines.len()).map(Task::At).collect(),
        before: lines.clone(),
        after: lines,
    }
}

/// Writes the lines of the file `name` of `side` as `change` leaves them,
/// as another writer would; gives what `change` gives.
fn outside<T>(
    side: &mut Side,
    name: &str,
    change: impl FnOnce(&mut Vec<String>) -> T,
) -> T {
    let path = side.dir.path().join(name);
    let mut lines = side.lines(name);
    let out = change(&mut lines);
    let new = lines.iter().fold(String::new(), |all, l| all + l + "\n");
    fs::write(&path, &new).unwrap_or_else(|e| panic!("{e}"));
    out
}

/// Where each line of `before` went at the edit `op` at the line `at`, to
/// the lines `after`: none when it changed or went, or when the edit left
/// its text on more or fewer lines, so that it cannot be told from a twin.
/// An edit 6 is read before the key, which so follows no line of it.
fn went([before, after]: [&[String]; 2], op: u8, at: usize) -> Wents {
    let went = |i: usize| match (op, i.cmp(&at)) {
        _ if count(before, &before[i]) != count(after, &before[i]) => {
            Vec::new()
        }
        (1, Ordering::Greater) => vec![i - 1],
        (2, Ordering::Greater) | (3, _) => vec![i + 1],
        (5, _) if i >= at => vec![i + 1],
        _ => vec![i],
    };
    (0..before.len()).map(went).collect()
}

/// Where a row held on each line of `before` may go, as the list follows
/// a line: where the diff to `after` puts it (an edited line in its
/// place), any line with its very bytes (a twin cannot be told from it),
/// or the line that took its `id:` when it lost it.
fn held(before: &[String], after: &[String], op: u8) -> Wents {
    let first = before.iter().zip(after).take_while(|(b, a)| b == a);
    let first = first.count();
    let diff = |i: usize| match (op, i.cmp(&first)) {
        (0 | 1, Ordering::Equal) => None,
        (0 | 6, _) | (_, Ordering::Less) => Some(i),
        (1, _) => Some(i - 1),
        _ => Some(i + 1),
    };
    let held = |i: usize| diff(i).or_else(|| (op == 0).then_some(i));
    let went = |i: usize| {
        let id = id_word(&before[i]).filter(|_| op == 6)?;
        let lost = after.get(i).and_then(|l| id_word(l)) != Some(id);
        let gained = |&j: &usize| {
            id_word(&after[j]) == Some(id)
                && before.get(j).and_then(|l| id_word(l)) != Some(id)
        };
        (0..after.len()).find(gained).filter(|_| lost)
    };
    let copies =
        |i: usize| (0..after.len()).filter(move |&j| after[j] == before[i]);
    (0..before.len())
        .map(|i| {
            held(i)
                .into_iter()
                .chain(went(i))
                .chain(copies(i))
                .collect()
        })
        .collect()
}

/// Makes the edit `op` at the line `at` of `lines`; `arg` picks a line
/// that comes in, and `matches` text the search `A` matches.
fn edit(
    lines: &mut Vec<String>,
    op: u8,
    at: usize,
    (arg, matches): (usize, bool),
) {
    match op {
        // With bit 3, the text added is one the search `A` matches.
        0 => lines[at].push_str(if matches { " +A" } else { " +r" }),
        6 => {}
        1 => drop(lines.remove(at)),
        2 => lines.insert(at, lines[at].clone()),
        3 => lines.insert(0, LINES[arg % LINES.len()].into()),
        4 => lines.push(lines[at].clone()),
        _ => lines.insert(at, LINES[arg % LINES.len()].into()),
    }
}

/// The `id:` word of `line`, if it has one.
fn id_word(line: &str) -> Option<&str> {
    line.split(' ').find(|w| w.starts_with("id:"))
}

/// How an outside edit gives the `id:` of a line to another line: the
/// line `arg` picks moves it to the next one, when that has none
/// (`SHIFT`); or, of the lines with an id, the one `arg` picks gives it to
/// another task line `arg` picks that holds another or none, copying it
/// there (a twin made), moving it there, or swapping it with that line's.
/// A twin may give, when no line holds it, the id a line put back may hold
/// ([`POOL_ID`]): only an id another writer brings back from nowhere can be
/// one an undo makes shared, the step having left it on one line at most.
/// A line given an id loses the one it held.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reid {
    Shift,
    Twin,
    Move,
    Swap,
}

impl Reid {
    /// The edit the step byte `op` makes, if it moves an id.
    fn of(op: u8) -> Option<Self> {
        let kinds = [Self::Twin, Self::Move, Self::Swap];
        let mut reids = REIDS.iter().zip(kinds);
        let reid = reids.find(|(bytes, _)| bytes.contains(&op));
        reid.map(|(_, how)| how)
            .or_else(|| SHIFT.contains(&op).then_some(Self::Shift))
    }

    /// Makes the edit on `lines`, the bytes `arg` picking the lines; tells
    /// whether it could.
    fn make(self, lines: &mut [String], arg: usize) -> bool {
        let picked = match self {
            Self::Shift => shift(lines, arg),
            Self::Twin | Self::Move | Self::Swap => self.pick(lines, arg),
        };
        let Some((at, given, to)) = picked else {
            return false;
        };
        let other = id_word(&lines[to]).map(str::to_owned);
        match (self, at) {
            (Self::Twin, _) | (_, None) => {}
            (Self::Swap, Some(at)) => put(&mut lines[at], other.as_deref()),
            (Self::Shift | Self::Move, Some(at)) => put(&mut lines[at], None),
        }
        put(&mut lines[to], Some(&given));
        true
    }

    /// The line whose `id:` goes (none for [`POOL_ID`]), the id and the
    /// line it goes to, as `arg` picks them, for a twin, move or swap.
    fn pick(self, lines: &[String], arg: usize) -> Picked {
        let id = |at: Option<usize>| {
            at.map_or(Some(POOL_ID), |i| id_word(&lines[i]))
        };
        let pool = self == Self::Twin
            && !lines.iter().any(|l| id_word(l) == Some(POOL_ID));
        let held: Vec<Option<usize>> = (0..lines.len())
            .map(Some)
            .filter(|&i| id(i).is_some())
            .chain(pool.then_some(None))
            .collect();
        let &at = held.get(arg % held.len().max(1))?;
        let given = id(at)?;
        let took = |&i: &usize| {
            let other = id(Some(i));
            Some(i) != at
                && !lines[i].trim().is_empty()
                && other != Some(given)
                && (self != Self::Swap || other.is_some())
        };
        let to: Vec<usize> = (0..lines.len()).filter(took).collect();
        let to = to.get(arg / held.len() % to.len().max(1))?;
        Some((at, given.to_owned(), *to))
    }
}

/// What [`Reid::pick`] picks.
type Picked = Option<(Option<usize>, String, usize)>;

/// The line `arg` picks and its `id:`, which goes to the line after it
/// when that has none, for a `SHIFT` byte.
fn shift(lines: &[String], arg: usize) -> Picked {
    let at = arg % lines.len().max(1);
    let given = lines.get(at).and_then(|l| id_word(l))?;
    let free = lines.get(at + 1).is_some_and(|l| id_word(l).is_none());
    free.then(|| (Some(at), given.to_owned(), at + 1))
}

/// The `id:` a twin gives a line when no line holds it: another writer
/// typing the id of the pool's `Blocker id:b`, which a line put back may
/// hold.
const POOL_ID: &str = "id:b";

/// Gives `line` the `id:` word `id` in place of its own, or takes its own
/// off for none.
fn put(line: &mut String, id: Option<&str>) {
    let own = id_word(line).map(str::to_owned);
    let mut words: Vec<&str> = line
        .split(' ')
        .filter(|w| Some(*w) != own.as_deref())
        .collect();
    words.extend(id);
    *line = words.join(" ");
}

/// How many of `lines` hold `text`.
fn count(lines: &[String], text: &String) -> usize {
    lines.iter().filter(|l| *l == text).count()
}

/// What became of each task of the file `before` in `after`, as the edit
/// `op` at the line `at` made it.
fn tasks([before, after]: [&[String]; 2], op: u8, at: usize) -> Vec<Task> {
    let task = |i: usize| {
        let now = count(after, &before[i]);
        match (op, i.cmp(&at)) {
            _ if now > 0 && now != count(before, &before[i]) => Task::Twin,
            (6, _) if after.get(i) != Some(&before[i]) => Task::Edited(i),
            (0, Ordering::Equal) if count(after, &after[i]) > 1 => Task::Twin,
            (0, Ordering::Equal) => Task::Edited(i),
            (1, Ordering::Equal) => Task::Gone,
            (1, Ordering::Greater) => Task::At(i - 1),
            (2 | 5, Ordering::Greater) | (5, Ordering::Equal) | (3, _) => {
                Task::At(i + 1)
            }
            _ => Task::At(i),
        }
    };
    (0..before.len()).map(task).collect()
}

/// Where each line of `start` stands in `now`: on its line when it is
/// there unchanged, its text on as many lines as in `start` and it at the
/// same rank among them, and the lines both hold stand in one order; else
/// lost.
fn kept(start: &[String], now: &[String]) -> Vec<Task> {
    let on = |lines: &[String], text: &String| -> Vec<usize> {
        (0..lines.len()).filter(|&i| lines[i] == *text).collect()
    };
    let ordered = one_order(start, now);
    let task = |i: usize| {
        let (was, is) = (on(start, &start[i]), on(now, &start[i]));
        let rank = was.iter().position(|&at| at == i);
        match rank.and_then(|rank| is.get(rank)) {
            Some(&at) if ordered && was.len() == is.len() => Task::At(at),
            _ => Task::Gone,
        }
    };
    (0..start.len()).map(task).collect()
}

/// Whether the lines `a` and `b` both hold, blank ones aside, stand in one
/// order: a longest run of lines common to both, in order, takes every copy
/// of a text that both hold.
fn one_order(a: &[String], b: &[String]) -> bool {
    let [a, b] = [a, b].map(|lines| {
        let full = lines.iter().filter(|l| !l.trim().is_empty());
        full.map(String::as_bytes).collect::<Vec<_>>()
    });
    let mut rest = b.clone();
    let mut take = |x: &&[u8]| {
        rest.iter()
            .position(|y| y == x)
            .map(|j| rest.swap_remove(j))
    };
    lcs(&a, &b) == a.iter().filter_map(&mut take).count()
}

/// What became of a task of the todo file, as the edit made it.
#[derive(Clone, Copy)]
enum Task {
    /// On this line, as it was.
    At(usize),
    /// On this line, with the text the edit added.
    Edited(usize),
    /// Gone from the file.
    Gone,
    /// Its text stands in the file still, but on another number of lines:
    /// no reader can tell which of them is the task.
    Twin,
}

/// What an outside edit did: where each line went and where a row held
/// there goes (see [`rewrite`]), what became of each task, and the lines
/// of the todo file before the edit and after it.
struct Rewrite {
    moved: Wents,
    held: Helds,
    tasks: Vec<Task>,
    before: Vec<String>,
    after: Vec<String>,
}

/// For each line of a file, the lines it may now be.
pub(super) type Wents = Vec<Vec<usize>>;

/// For the todo file and the done file, where each line goes, or none when
/// every line stays.
pub(super) type Helds = [Option<Wents>; 2];

/// The places a sticky row at `at` may be at after a reading, given where
/// each line of its file went.
pub(super) fn followed(at: Place, kept: Option<&Helds>) -> Vec<Place> {
    let file = match at.source {
        Source::Todo => 0,
        Source::Done => 1,
    };
    match kept.and_then(|held| held[file].as_ref()) {
        Some(map) => map
            .get(at.nr.index())
            .into_iter()
            .flatten()
            .filter_map(|&i| Nr::from_index(i))
            .map(|nr| Place { nr, ..at })
            .collect(),
        _ => vec![at],
    }
}

/// Which of the rows sticky `now`, after a reading, no row sticky before
/// it may be: the first that none of `was`, where each of those may go,
/// holds, or the first past their count, as one row is not on two lines.
/// One row on two lines while another sticky row went passes (fp4y).
pub(super) fn unfollowed<T: PartialEq>(
    was: &[Vec<T>],
    now: &[T],
) -> Option<usize> {
    let held = |p: &T| was.iter().flatten().any(|w| w == p);
    (now.iter().position(|p| !held(p)))
        .or_else(|| (now.len() > was.len()).then_some(was.len()))
}

/// Another writer changes the file between the count and the key, and the
/// list reads it then when `op` says the watcher does, else only after the
/// key.
fn behind(
    side: &mut Side,
    (op, arg, count, key): (u8, usize, &str, &str),
    trail: &[String],
) -> (super::Refuses, Covered) {
    normal(&mut side.model);
    keys(&mut side.model, count);
    // A loss the keys before left stands: the first write is refused.
    let seen = side.model.lost.owed() == Owed::Seen;
    let typed = side.model.typed_count();
    let places = |m: &Model| m.rows_of(typed).iter().map(Row::place).collect();
    let mut covered: Vec<Place> = places(&side.model);
    let unheld = side.model.visual.is_none();
    let Rewrite {
        moved,
        held,
        mut tasks,
        before: mut lines,
        after,
    } = rewrite(side, op, arg);
    let open_first = op & 4 == 0;
    if open_first {
        side.moved = Some(moved);
    } else {
        side.reading(Some(&held), |m| drop(reload(m)), trail);
        // Where nothing was typed (a digit dropped after a key that matched
        // nothing, or an empty list) and nothing is selected, the key aims at
        // the rows after the reading: it takes the row the reading put under
        // the cursor, as it stands.
        if unheld && typed == 0 {
            (covered, tasks, lines) = (places(&side.model), Vec::new(), after);
        }
    }
    let lit = asked(&side.model, key).is_none_or(|(_, a)| !dim(a));
    side.checked(key, trail);
    side.moved = None;
    // A key that read the file left every line where the list now has it;
    // one that did not leaves the reading to move the sticky rows.
    let unread = !side.read();
    side.reading(unread.then_some(&held), |m| drop(reload(m)), trail);
    // A prompt key the footer lit over tasks of the todo file opens,
    // whatever the edit did to them.
    let todo = covered.iter().all(|p| p.source == Source::Todo);
    let opener = OPENERS.iter().any(|&(k, _)| k == key);
    let typing = side.typing();
    let none = covered.is_empty();
    assert!(!opener || !lit || !todo || none || typing, "{trail:?}");
    let refuses =
        typing.then(|| open(side, &covered, &tasks, (open_first, typed > 0)));
    let refuses = refuses.map(|refuses| (refuses | seen, open_first));
    (
        refuses,
        Covered {
            places: covered,
            tasks,
            lines,
        },
    )
}

/// Leaves a key begun and VISUAL, so that a count or selection is typed in
/// NORMAL with no keys before it.
fn normal(model: &mut Model) {
    if model.matchers.values().any(Matcher::cancels) {
        keys(model, "<Esc>");
    }
    if model.visual.is_some() {
        keys(model, "<Esc>");
    }
}

/// Notes the lines a prompt opened on the tasks `covered` writes, each
/// where the edit took it, and tells whether its first `<CR>` refuses.
/// Read before the prompt opened, they are those the list shows, when they
/// stand in one run; the first `<CR>` refuses for a count, or when one
/// changed or is not shown. Read after, they are all of them, or none when
/// one is not shown; the first `<CR>` refuses when one changed or another
/// task stands between them now. None when one has a twin.
fn open(
    side: &mut Side,
    covered: &[Place],
    tasks: &[Task],
    (open_first, counted): (bool, bool),
) -> bool {
    let row_of = side.model.row_index();
    let task = |p: &Place| {
        let task =
            tasks.get(p.nr.index()).filter(|_| p.source == Source::Todo);
        task.copied().unwrap_or_else(|| Task::At(p.nr.index()))
    };
    let went = |p: &Place| match task(p) {
        Task::Twin => None,
        Task::Gone => Some(None),
        Task::At(i) | Task::Edited(i) => {
            Some(Nr::from_index(i).map(|nr| Place { nr, ..*p }))
        }
    };
    let went: Option<Vec<_>> = covered.iter().map(went).collect();
    let twin = went.is_none();
    let on: Vec<(Place, usize)> = (went.into_iter().flatten().flatten())
        .filter_map(|p| Some((p, row_of(p)?)))
        .collect();
    let rows: Vec<usize> = on.iter().map(|&(_, row)| row).collect();
    let edited = covered.iter().any(|p| matches!(task(p), Task::Edited(_)));
    let all = on.len() == covered.len();
    // A field whose line changed writes nothing.
    let field = side.model.edit.is_some();
    let (writes, refuses) = if open_first {
        (all && !(field && edited), edited || !one_run(&rows))
    } else {
        (one_run(&rows), counted || edited || !all)
    };
    let writes = writes && !twin;
    let on = on.iter().filter(|_| writes);
    side.opened = on.map(|&(p, _)| line(p)).collect();
    if side.opened.is_empty() {
        side.opened = vec![NOWHERE];
    }
    refuses
}

/// Whether `rows` stand next to each other, in any order.
fn one_run(rows: &[usize]) -> bool {
    let (lo, hi) = (rows.iter().min(), rows.iter().max());
    lo.zip(hi).is_some_and(|(lo, hi)| hi - lo + 1 == rows.len())
}

/// The step bytes for an outside edit that gives the line the next byte
/// picks a tag, each with its tag: a second `owner:`, which a stop names
/// no more than the first; an `id:` lsty may not write, which a `:dep` on
/// it refuses, its hint giving the task a new id; a `rec:` that is not
/// valid, of which `x` makes no next task. No other seed holds them, so
/// the others keep their keys.
const TAGS: [(u8, &str); 3] = [
    (0xBE, "owner:agent3"),
    (0xC1, "id:old/key"),
    (0xCF, "rec:often"),
];

/// The tag the step byte `op` puts on a line behind the list, if it is one
/// of [`TAGS`].
pub(super) fn tag_of(op: u8) -> Option<&'static str> {
    TAGS.iter().find(|(b, _)| *b == op).map(|(_, tag)| *tag)
}

/// Gives the task line `at` picks the tag `tag` (one of [`TAGS`]), as
/// another writer would, and reads it: a line no key of the list could
/// write without a warning. A blank line stays blank: a tag alone there is
/// no task.
pub(super) fn tag_behind(
    side: &mut Side,
    (at, tag): (usize, &str),
    trail: &[String],
) {
    outside(side, "todo.txt", |lines| {
        let mut tasks: Vec<_> =
            lines.iter_mut().filter(|l| !l.trim().is_empty()).collect();
        let n = tasks.len().max(1);
        if let Some(line) = tasks.get_mut(at % n) {
            line.push(' ');
            line.push_str(tag);
        }
    });
    side.reading(None, |m| drop(reload(m)), trail);
}

/// Another program writes the line `text` at the end of the todo file;
/// gives the key that goes to it.
pub(super) fn bare_behind(
    side: &mut Side,
    text: &str,
    trail: &mut Vec<String>,
) -> (&'static str, &'static str) {
    trail.push(format!("{text} behind"));
    outside(side, "todo.txt", |lines| lines.push(text.to_owned()));
    side.reading(None, |m| drop(reload(m)), trail);
    ("G", "")
}

/// Whether the step byte `op` is an outside edit and a key after it.
pub(super) fn rewrites(op: u8) -> bool {
    op >= REWRITE
        || op == OPENER
        || op == AMID
        || AFTER.contains(&op)
        || SHIFT.contains(&op)
        || DONE_SHIFT.contains(&op)
        || REIDS.iter().flatten().any(|&b| b == op)
}

impl Side {
    /// The lines of the file `name`.
    fn lines(&self, name: &str) -> Vec<String> {
        let path = self.dir.path().join(name);
        let text = fs::read_to_string(path).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}

/// The tasks a key covered, by their places in the todo file `lines`, and
/// what the edit made of each.
pub(super) struct Covered {
    places: Vec<Place>,
    tasks: Vec<Task>,
    lines: Vec<String>,
}

/// An outside edit while a field or prompt is open: `op` and the line `arg`
/// pick it, as for `rewrite`; with the tasks the key covered.
pub(super) struct Amid {
    edit: (u8, usize),
    covered: Covered,
}

impl Amid {
    /// Makes the edit, the list reading it at once, and tells whether the
    /// next `<CR>` refuses. Each task goes on from where the first edit
    /// left it (see `open`); a field lost there finds its line again when
    /// it is kept from the lines the key read (see `kept`).
    pub(super) fn make(
        self,
        side: &mut Side,
        trail: &mut Vec<String>,
    ) -> bool {
        let (op, arg) = self.edit;
        trail.push(format!("rewrite {op} {arg} amid"));
        let edit = rewrite(side, op, arg);
        side.reading(Some(&edit.held), |m| drop(reload(m)), trail);
        let Covered {
            places,
            tasks,
            lines,
        } = self.covered;
        let field = side.model.edit.is_some();
        let found = kept(&lines, &edit.after);
        let task =
            |i: usize| match tasks.get(i).copied().unwrap_or(Task::At(i)) {
                _ if field => found[i],
                Task::At(at) | Task::Edited(at) => edit.tasks[at],
                lost @ (Task::Gone | Task::Twin) => lost,
            };
        let tasks: Vec<Task> = (0..lines.len()).map(task).collect();
        open(side, &places, &tasks, (true, false))
    }
}

/// A rewrite behind the list's back and the key pressed after it: `op`
/// picks which, the bytes after it the line, the count and the key. For
/// `OPENER` the key opens a prompt, and the text that ends it follows. For
/// `AMID` the low four bits of a byte pick the edit, read after the key,
/// and the high four, when not all zero, a second at the next line, read
/// after a refused `<CR>`; the next byte the key (`AMIDST`) and the count;
/// a field takes none.
pub(super) fn rewriting(
    side: &mut Side,
    op: u8,
    bytes: &mut impl Iterator<Item = u8>,
    trail: &mut Vec<String>,
) {
    let mut next = || usize::from(bytes.next().unwrap_or(0));
    let arg = next();
    let edit = |b: usize| REWRITE | u8::try_from(b & 15).unwrap_or_default();
    let mut between = None;
    let (op, count, (key, then)) = match op {
        OPENER => (
            edit(next()),
            ["2", "3", "vj"][next() % 3],
            OPENERS[next() % OPENERS.len()],
        ),
        AMID => {
            let (b, pick) = (next(), next());
            let op = edit(b & !4);
            between = (b > 15).then(|| (edit(b >> 4), arg + 1));
            let (key, then) = AMIDST[pick % AMIDST.len()];
            let count = ["", "2", "vj"][pick / AMIDST.len() % 3];
            (op, if key == "a" { "" } else { count }, (key, then))
        }
        REWRITE.. => (
            op,
            ["", "2", "3"][next() % 3],
            (STALE[next() % STALE.len()], ""),
        ),
        _ => (op, "", (["u", "<C-r>"][usize::from(op & 8 != 0)], "")),
    };
    trail.push(format!("rewrite {op} {arg} {count}{key}"));
    let (refuses, covered) = behind(side, (op, arg, count, key), trail);
    let between = between.map(|edit| Amid { edit, covered });
    fill(side, then, (refuses, between), trail);
}

#[cfg(test)]
#[path = "behind_tests.rs"]
mod tests;

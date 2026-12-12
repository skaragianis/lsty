//! The outside edits of the `hints` fuzz: another writer changes the file
//! between a count and the key pressed after it.

use std::{cmp::Ordering, fs};

use lsty_core::{
    errs::{Nr, Source},
    lineid::fuzzing::lcs,
};

use super::{
    AFTER, AMID, AMIDST, LINES, Matcher, Model, NOWHERE, OPENER, OPENERS,
    Place, REWRITE, Row, STALE, Side, asked, dim, fill, keys, line, reload,
};

/// Changes the todo file in `dir` as another writer would: a line `arg`
/// picks gets more text, goes, or gets a twin next to it or, with bit 3,
/// at the end of the file, or a line comes first or, with bit 3, before
/// it. Tells where each line went: none when it changed, went or got a
/// twin, or a twin of it went; where a row held there goes, as the diff
/// has it, an edited line in its place, which is how the list itself
/// follows a sticky row, not a rule of its own; what became of each task,
/// as the edit made it; and the lines before the edit and after it.
fn rewrite(side: &mut Side, op: u8, arg: usize) -> Rewrite {
    outside(side, |lines| {
        let n = lines.len();
        let at = arg % n.max(1);
        let matches = op >= REWRITE && op & 8 != 0;
        let op = match op % 4 {
            _ if at >= n => 3,
            3 if matches => 4,
            2 if matches => 5,
            op => op,
        };
        let before = lines.clone();
        let twin = edit(lines, op, at, (arg, matches));
        Rewrite {
            moved: went(&before, op, at, twin.as_ref()),
            held: held(&before, lines, op),
            tasks: tasks([&before, lines], op, at),
            before,
            after: lines.clone(),
        }
    })
}

/// Writes the lines of the todo file of `side` as `change` leaves them, as
/// another writer would; gives what `change` gives.
fn outside<T>(
    side: &mut Side,
    change: impl FnOnce(&mut Vec<String>) -> T,
) -> T {
    let path = side.dir.path().join("todo.txt");
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let out = change(&mut lines);
    let new = lines.iter().fold(String::new(), |all, l| all + l + "\n");
    fs::write(&path, &new).unwrap_or_else(|e| panic!("{e}"));
    side.rewritten(text.into_bytes(), new.into_bytes());
    out
}

/// Where each line of `before` went at the edit `op` at the line `at`:
/// none when it changed, went or got a twin, or a twin of it went.
fn went(before: &[String], op: u8, at: usize, twin: Option<&String>) -> Wents {
    let went = |i: usize| match (op, i.cmp(&at)) {
        _ if twin == Some(&before[i]) => Vec::new(),
        (0 | 1, Ordering::Equal) => Vec::new(),
        (1, Ordering::Greater) => vec![i - 1],
        (2, Ordering::Greater) | (3, _) => vec![i + 1],
        (5, _) if i >= at => vec![i + 1],
        _ => vec![i],
    };
    (0..before.len()).map(went).collect()
}

/// Where a row held on each line of `before` goes, as the diff to `after`
/// has it: an edited line in its place.
fn held(before: &[String], after: &[String], op: u8) -> Wents {
    let first = before.iter().zip(after).take_while(|(b, a)| b == a);
    let first = first.count();
    let diff = |i: usize| match (op, i.cmp(&first)) {
        (0 | 1, Ordering::Equal) => None,
        (0, _) | (_, Ordering::Less) => Some(i),
        (1, _) => Some(i - 1),
        _ => Some(i + 1),
    };
    let held = |i: usize| diff(i).or_else(|| (op == 0).then_some(i));
    (0..before.len())
        .map(|i| held(i).into_iter().collect())
        .collect()
}

/// Makes the edit `op` at the line `at` of `lines`; `arg` picks a line
/// that comes in, and `matches` text the search `A` matches. Tells the
/// text that came in or went, if a line did.
fn edit(
    lines: &mut Vec<String>,
    op: u8,
    at: usize,
    (arg, matches): (usize, bool),
) -> Option<String> {
    match op {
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
        3 => {
            lines.insert(0, LINES[arg % LINES.len()].into());
            Some(lines[0].clone())
        }
        4 => {
            lines.push(lines[at].clone());
            Some(lines[at].clone())
        }
        _ => {
            lines.insert(at, LINES[arg % LINES.len()].into());
            Some(lines[at].clone())
        }
    }
}

/// What became of each task of the file `before` in `after`, as the edit
/// `op` at the line `at` made it.
fn tasks([before, after]: [&[String]; 2], op: u8, at: usize) -> Vec<Task> {
    let count = |lines: &[String], text: &String| {
        lines.iter().filter(|l| *l == text).count()
    };
    let task = |i: usize| {
        let now = count(after, &before[i]);
        match (op, i.cmp(&at)) {
            _ if now > 0 && now != count(before, &before[i]) => Task::Twin,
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
    held: Wents,
    tasks: Vec<Task>,
    before: Vec<String>,
    after: Vec<String>,
}

/// For each line of a file, the lines it may now be.
pub(super) type Wents = Vec<Vec<usize>>;

/// The places a sticky row at `at` may be at after a reading, given where
/// each line of the todo file went.
pub(super) fn followed(at: Place, kept: Option<&[Vec<usize>]>) -> Vec<Place> {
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
) -> (super::Refuses, Covered) {
    normal(&mut side.model);
    keys(&mut side.model, count);
    let typed = side.model.typed_count();
    let places = |m: &Model| m.rows_of(typed).iter().map(Row::place).collect();
    let (mut covered, empty): (Vec<Place>, _) =
        (places(&side.model), side.model.rows.is_empty());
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
        // Over an empty list nothing was typed: the key takes the row the
        // reading put under the cursor, as it stands.
        if empty && typed == 0 {
            (covered, tasks, lines) = (places(&side.model), Vec::new(), after);
        }
    }
    let lit = asked(&side.model, key).is_none_or(|(_, a)| !dim(a));
    side.checked(key, trail);
    side.moved = None;
    // A key that read the file left every line where the list now has it;
    // one that did not leaves the reading to move the sticky rows.
    let unread = !side.read();
    side.reading(unread.then_some(&held[..]), |m| drop(reload(m)), trail);
    // A prompt key the footer lit over tasks of the todo file opens,
    // whatever the edit did to them.
    let todo = covered.iter().all(|p| p.source == Source::Todo);
    let opener = OPENERS.iter().any(|&(k, _)| k == key);
    let typing = side.typing();
    let none = covered.is_empty();
    assert!(!opener || !lit || !todo || none || typing, "{trail:?}");
    let refuses =
        typing.then(|| open(side, &covered, &tasks, (open_first, typed > 0)));
    let refuses = refuses.map(|refuses| (refuses, open_first));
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

/// Gives the task line `at` picks a second `owner:`, as another writer
/// would, and reads it: a line no key of the list could write without a
/// warning. A blank line stays blank: an owner alone there is no task.
pub(super) fn second_owner(side: &mut Side, at: usize, trail: &[String]) {
    outside(side, |lines| {
        let mut tasks: Vec<_> =
            lines.iter_mut().filter(|l| !l.trim().is_empty()).collect();
        let n = tasks.len().max(1);
        if let Some(line) = tasks.get_mut(at % n) {
            line.push_str(" owner:agent3");
        }
    });
    side.reading(None, |m| drop(reload(m)), trail);
}

/// Whether the step byte `op` is an outside edit and a key after it.
pub(super) fn rewrites(op: u8) -> bool {
    op >= REWRITE || op == OPENER || op == AMID || AFTER.contains(&op)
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

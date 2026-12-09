//! The outside edits of the `hints` fuzz: another writer changes the file
//! between a count and the key pressed after it.

use std::{cmp::Ordering, fs, path::Path};

use lsty_core::errs::{Nr, Source};

use super::{
    AFTER, LINES, Matcher, NOWHERE, OPENER, OPENERS, Place, REWRITE, Row,
    STALE, Side, asked, dim, fill, keys, reload,
};

/// Changes the todo file in `dir` as another writer would: a line `arg`
/// picks gets more text, goes, or gets a twin next to it or, with bit 3,
/// at the end of the file, or a line comes first or, with bit 3, before
/// it. Tells where each line went: none when it changed, went or got a
/// twin, or a twin of it went; where a row held there goes, as the diff
/// has it, an edited line in its place, which is how the list itself
/// follows a sticky row, not a rule of its own; and what became of each
/// task, as the edit made it.
fn rewrite(dir: &Path, op: u8, arg: usize) -> (Wents, Wents, Vec<Task>) {
    let path = dir.join("todo.txt");
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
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
    let twin = edit(&mut lines, op, at, (arg, matches));
    let text = lines.iter().fold(String::new(), |all, l| all + l + "\n");
    fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    let moved = went(&before, op, at, twin.as_ref());
    (
        moved,
        held(&before, &lines, op),
        tasks([&before, &lines], op, at),
    )
}

/// Where each line of `before` went at the edit `op` at the line `at`:
/// none when it changed, went or got a twin, or a twin of it went.
fn went(before: &[String], op: u8, at: usize, twin: Option<&String>) -> Wents {
    let went = |i: usize| match (op, i.cmp(&at)) {
        _ if matches!(op, 1 | 4) && twin == Some(&before[i]) => Vec::new(),
        (0..=2, Ordering::Equal) => Vec::new(),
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
) -> Option<(bool, bool)> {
    // The count or selection is typed in NORMAL, with no keys before it.
    if side.model.matchers.values().any(Matcher::cancels) {
        keys(&mut side.model, "<Esc>");
    }
    if side.model.visual.is_some() {
        keys(&mut side.model, "<Esc>");
    }
    keys(&mut side.model, count);
    let typed = side.model.typed_count();
    let covered: Vec<Place> =
        side.model.rows_of(typed).iter().map(Row::place).collect();
    let (moved, held, tasks) = rewrite(side.dir.path(), op, arg);
    if op & 4 == 0 {
        side.moved = Some(moved);
    } else {
        side.reading(Some(&held), |m| drop(reload(m)), trail);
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
    let open_first = op & 4 == 0;
    let refuses =
        typing.then(|| open(side, &covered, &tasks, (open_first, typed > 0)));
    refuses.map(|refuses| (refuses, open_first))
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
        .filter_map(|p| Some((p, *row_of.get(&p)?)))
        .collect();
    let rows: Vec<usize> = on.iter().map(|&(_, row)| row).collect();
    let edited = covered.iter().any(|p| matches!(task(p), Task::Edited(_)));
    let all = on.len() == covered.len();
    let (writes, refuses) = if open_first {
        (all, edited || !one_run(&rows))
    } else {
        (one_run(&rows), counted || edited || !all)
    };
    let at = |p: &Place| (p.source as usize, p.nr.index());
    let writes = writes && !twin;
    side.opened = on.iter().filter(|_| writes).map(|(p, _)| at(p)).collect();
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

/// Whether the step byte `op` is an outside edit and a key after it.
pub(super) fn rewrites(op: u8) -> bool {
    op >= REWRITE || op == OPENER || AFTER.contains(&op)
}

/// A rewrite behind the list's back and the key pressed after it: `op`
/// picks which, the bytes after it the line, the count and the key. For
/// `OPENER` the key opens a prompt, and the text that ends it follows.
pub(super) fn rewriting(
    side: &mut Side,
    op: u8,
    bytes: &mut impl Iterator<Item = u8>,
    trail: &mut Vec<String>,
) {
    let mut next = || usize::from(bytes.next().unwrap_or(0));
    let arg = next();
    let (op, count, (key, then)) = match op {
        OPENER => (
            REWRITE | u8::try_from(next() & 15).unwrap_or_default(),
            ["2", "3", "vj"][next() % 3],
            OPENERS[next() % OPENERS.len()],
        ),
        REWRITE.. => (
            op,
            ["", "2", "3"][next() % 3],
            (STALE[next() % STALE.len()], ""),
        ),
        _ => (op, "", (["u", "<C-r>"][usize::from(op & 8 != 0)], "")),
    };
    trail.push(format!("rewrite {op} {arg} {count}{key}"));
    let refuses = behind(side, (op, arg, count, key), trail);
    fill(side, then, refuses, trail);
}

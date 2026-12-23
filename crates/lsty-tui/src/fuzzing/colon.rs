//! The `:` steps of the `hints` property: a command typed on one row, or
//! linking two.

use lsty_core::errs::Clause;

use super::{
    Files, Kind, Message, Name, Rows, Side, Spot, id_at, in_todo, keys, line,
    pressed::line_named, shown, twins::dep_held, waits::waits_on_one,
};

/// A step byte in this range is a `:` command on one task, its low bits
/// picking the command (see `colon`). The range is none of the bytes the
/// seeds hold, so the seeds keep their keys.
const COLON: std::ops::RangeInclusive<u8> = 0xD1..=0xD6;

/// A step byte in this range links a task to another with `:dep`, or unlinks
/// it with `:undep` (see `link`). The range is none of the bytes the seeds
/// hold.
const DEP: std::ops::RangeInclusive<u8> = 0xDE..=0xDF;

/// The step byte that runs `:do` on two rows the next two bytes pick, as
/// `DEP` picks them (see `link`). No seed held it before it.
const PAIR: u8 = 0xCB;

/// The step byte that runs `:dep` of two rows on a third, which the next
/// three bytes pick (see `both`). No seed held it before it.
const BOTH: u8 = 0x91;

mod both;

/// A `:` command on two tasks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Two {
    /// `:dep` of the first on the second.
    Dep,
    /// `:undep` of the first on the second.
    Undep,
    /// `:do` of both.
    Do,
}

/// Whether the step byte `op` is a `:` command.
pub(super) fn is(op: u8) -> bool {
    COLON.contains(&op) || DEP.contains(&op) || [PAIR, BOTH].contains(&op)
}

/// The `:` command the step byte `op` picks, with the bytes it takes.
pub(super) fn run(
    side: &mut Side,
    op: u8,
    bytes: &mut impl Iterator<Item = u8>,
    trail: &mut Vec<String>,
) {
    let mut next = || bytes.next().unwrap_or(0);
    if COLON.contains(&op) {
        let how = usize::from(op - COLON.start());
        return colon(side, how, next(), trail);
    }
    if op == BOTH {
        return both::both(side, [next(), next(), next()], trail);
    }
    let two = match op {
        PAIR => Two::Do,
        _ if op & 1 == 0 => Two::Dep,
        _ => Two::Undep,
    };
    link(side, two, [next(), next()], trail);
}

/// A `:` command on one task, the byte after `op` picking the row: `do` or
/// `del` of a row by its place, by its `id:` or of the place after the last
/// row, which can be a line of the file. It must write on the row at that
/// place and no other line, and name that row (by its line or its `id:`
/// when no row shows it); past the last row it is no
/// task and writes nothing. In VISUAL the line holds the selection's range,
/// and the command is typed after it, to write on the selected rows only.
fn colon(side: &mut Side, how: usize, arg: u8, trail: &mut Vec<String>) {
    let Some(ranged) = colon_open(side, trail) else {
        return;
    };
    if ranged {
        // a space, as `del` alone reads as the keys d-e-l
        let text = ["do", "del "][how % 2];
        trail.push(format!("{text}<CR>"));
        keys(&mut side.model, text);
        let lines = side.model.rows_of(0).iter();
        side.opened = lines.map(|r| line(r.place())).collect();
        return side.checked("<CR>", trail);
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
    let id = row.and_then(|r| id_at(&files, r));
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
    let message = &side.model.message;
    let Some(row) = row else {
        let want = Clause::NoTask(place.to_string());
        assert_eq!(message.said(), [want.into()], "{trail:?}");
        return;
    };
    let mut said = Message::shown(message);
    // a place is named whatever the outcome; an `id:` may be refused as
    // ambiguous, so it is named when it wrote
    if !by_id || side.files() != files {
        let key = format!("{:?}: {trail:?}", message.said());
        let first = said.clauses.swap_remove(0);
        let now = shown(&side.model);
        assert!(of_row(first, (&now, &files), (row, place), &key), "{key}");
    }
}

/// Whether the first clause `c` of a `do` or `del` is of the task of `row`
/// as [`names`] has it: one that names a twin may name another line, one
/// that a delete would empty names a task that waits for it.
pub(super) fn of_row(
    c: super::said::Clause,
    (now, files): (&Rows, &Files),
    (row, place): (Spot, usize),
    key: &str,
) -> bool {
    matches!(c.kind, Kind::Twins(_))
        || empties_one_that_waits(&c, (now, files), row, key)
        || names(c.name, (now, files), (row, place), key)
}

/// Whether the clause `c` says a delete would empty a task that waits for
/// the task of `row`.
fn empties_one_that_waits(
    c: &super::said::Clause,
    (now, files): (&Rows, &Files),
    row: Spot,
    key: &str,
) -> bool {
    let named = c.name.as_ref().filter(|_| c.kind == Kind::Emptied);
    let named = named.map(|n| line_named(n, now, files, key));
    named.is_some_and(|at| waits_on_one(files, at, &[row]))
}

/// Whether `name` names the task of the line `row`, at `place` before the
/// key: by the row where it is now (`now`), else where it was, or, when no
/// row shows it, by its line or its `id:` in `files`.
fn names(
    name: Option<Name>,
    (now, files): (&Rows, &Files),
    (row, place): (Spot, usize),
    key: &str,
) -> bool {
    let at = now
        .iter()
        .find(|(_, r)| **r == row)
        .map_or(place, |(p, _)| *p);
    name.is_some_and(|n| match n.row() {
        Some(n) => n == at,
        None => line_named(&n, now, files, key) == row,
    })
}

/// Presses `:`; tells whether the command line it opened holds the range of
/// the selection, `'<,'>`, and nothing else; none when it holds other text.
fn colon_open(side: &mut Side, trail: &mut Vec<String>) -> Option<bool> {
    trail.push(":".to_owned());
    side.checked(":", trail);
    match side.model.line.as_ref()?.field.text() {
        "" => Some(false),
        "'<,'>" => Some(true),
        _ => None,
    }
}

/// `:dep` or `:undep` between the rows two bytes pick (a task and itself
/// too), or `:do` of both: the lines of both rows may change,
/// and the clauses it says are read against them.
fn link(side: &mut Side, two: Two, at: [u8; 2], trail: &mut Vec<String>) {
    if colon_open(side, trail) != Some(false) {
        return;
    }
    let rows = shown(&side.model);
    let place = |b: u8| 1 + usize::from(b) % rows.len().max(1);
    let [waits, on] = at.map(place);
    let text = match two {
        Two::Dep => format!("dep {waits} on {on}"),
        Two::Undep => format!("undep {waits} on {on}"),
        Two::Do => format!("do {waits},{on}"),
    };
    trail.push(format!("{text}<CR>"));
    keys(&mut side.model, &text);
    // `on` last: `waits_on` reads the task typed after `on` there.
    side.opened = [waits, on]
        .iter()
        .filter_map(|p| rows.get(p).copied())
        .collect();
    // the two lines on disk, where another writer may have moved them
    let lines = [waits, on].map(|p| {
        match rows.get(&p).map(|&r| side.follow(r)).as_deref() {
            Some(&[line]) => Some(line),
            _ => None,
        }
    });
    side.checked("<CR>", trail);
    if two == Two::Do || waits == on {
        return;
    }
    let (files, now) = (side.files(), shown(&side.model));
    let said = Message::shown(&side.model.message);
    dep_held(&said, lines, (&files, &now), &format!("{trail:?}"));
}

#[cfg(test)]
#[path = "colon_tests.rs"]
mod tests;

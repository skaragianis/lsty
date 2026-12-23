//! The interrupted moves a key finished, read by the lines they name.

use lsty_core::todotxt::Line;

use super::{
    At, Clause, Files, Kind, Name, Press, Rows, Spot, has_id, id_at, line_at,
    lines::done_of,
};

/// Names each task of a move `press` says it finished by the line it names
/// `now`: its row, its line, or the one line of the files after the key
/// its id finds ([`Press::spot`]), as an undo or a redo names it too
/// (`refound` in retell.rs). That line holds the `id:` that paired the
/// copies, which a key that is no undo or redo found on a line it acts on.
pub(super) fn name_finished(press: &mut Press<'_>, now: &Rows) {
    let (before, name) = (press.files[0], press.name);
    let (seen, history) = (press.seen, press.history());
    let acted = |id: &str| {
        let line = |at: &Spot| line_at(before, *at).unwrap_or_default();
        history || seen.iter().any(|at| has_id(line(at), id))
    };
    let now_at = |c: &Clause| {
        let n = c.kind.finished()?;
        let (files, (file, at)) = press.spot(n, At::After, now);
        let id = id_at(files, (file, at));
        assert!(id.is_some_and(|id| acted(&id)), "{n:?} finished: {name}");
        Some([Name::Line, Name::Done][file](at + 1))
    };
    let names: Vec<_> = press.said.clauses.iter().map(now_at).collect();
    for (c, named) in press.said.clauses.iter_mut().zip(names) {
        if let (Kind::Finished(n), Some(named)) = (&mut c.kind, named) {
            *n = named;
        }
    }
}

/// The lines of the done file that carry the `id:` of the tasks of a move
/// finished: the copy an interrupted move left there, which finishing it
/// writes over: the key wrote, the moves it says are those its step finished
/// ([`Press::joined`]), each once, and each left one line with its id of the
/// two it found. A todo line that was done before the key and stayed there is
/// of no pair of the step: only the count of its copies holds it. An undo or a
/// redo is not held to it: it gives the files back whatever ids their lines
/// shared.
pub(super) fn finished(
    press: &Press<'_>,
    [before, after]: [&Files; 2],
) -> Vec<(usize, usize)> {
    let kinds = press.said.clauses.iter().map(|c| &c.kind);
    let mut told: Vec<_> =
        kinds.filter_map(|k| Some(k.finished()?.line())).collect();
    told.sort_unstable();
    let joined = (0..2).flat_map(|f| press.joined(f)).map(|(at, _)| Some(at));
    let joined: Vec<_> = joined.collect();
    let done = |at| done_of(before, at) == Some(true);
    let stayed = |at: Spot| at.0 == 0 && press.back(at).is_some_and(done);
    told.retain(|at| joined.contains(at) || !at.is_some_and(stayed));
    assert!(
        press.history() || joined == told,
        "finished {told:?}, not the moves of the step: {}",
        press.name
    );
    let ids = press.said.finished(after);
    let held = |files: &Files, id: &str| -> Vec<Spot> {
        let lines = |f: usize| {
            let lines = files[f].split(|b| *b == b'\n').enumerate();
            lines.map(move |(at, l)| ((f, at), l))
        };
        let held = (0..2).flat_map(lines).filter(|(_, l)| has_id(l, id));
        held.map(|(at, _)| at).collect()
    };
    let mut had = Vec::new();
    for id in &ids {
        let (was, now) = (held(before, id), held(after, id));
        let moves = ids.iter().filter(|i| *i == id).count();
        let joined = now.len() + moves == was.len();
        assert!(
            before != after && (press.history() || joined),
            "wrote nothing, or {moves} moves of {id} left {now:?} of {was:?}: {}",
            press.name
        );
        had.extend(was.into_iter().filter(|at| at.0 == 1));
    }
    had
}

/// A line seen before and after a key, and whether it is of done.txt.
pub(super) type Seen<'a> = (&'a [u8], &'a [u8], bool);

/// Each seen line as the key found it and left it, and whether it is of
/// done.txt. A copy an interrupted move left, which the key finished the
/// move of a task onto, is left as it was when the key reached it before
/// that task and left it closed as it was; else it is that task, not seen
/// again.
pub(super) fn seen_lines<'a>(press: &Press<'a>) -> Vec<Seen<'a>> {
    // each copy a move went over, its line before, the first in the file
    // the first taken
    let mut over: Vec<_> = press.joined(1).collect();
    let mut taken = Vec::new();
    let mut seen = Vec::new();
    for &at in press.seen {
        let Some(was) = line_at(press.files[0], at) else {
            continue;
        };
        if taken.contains(&at) {
            continue;
        }
        let copy = over.iter().any(|o| o.1 == at);
        let left = press.left(at);
        if !copy {
            seen.push((was, left, at.0 == 1));
        } else if shut(was) == shut(left) {
            seen.push((was, was, true));
        }
        let from = |o: &(Spot, Spot)| press.sent(o.0).any(|l| l == was);
        if at.0 == 0
            && let Some(i) = over.iter().position(from)
        {
            taken.push(over.remove(i).1);
        }
    }
    seen
}

/// Whether the line `l` is done, and whether it is won't do.
fn shut(l: &[u8]) -> (bool, bool) {
    let line = Line::parse(l);
    (line.is_done(), line.has_wontdo())
}

//! The interrupted moves a key finished, read by the lines they name.

use super::{
    Files, Kind, Name, Press, Rows, Spot, has_id, id_at, line_at, line_named,
};

/// Names each task of a move `press` says it finished by the line it names
/// `now`: its row, its line, or the one line of the files after the key
/// its id finds (`line_named`), as an undo or a redo names it too
/// (`refound` in retell.rs). That line holds the `id:` that paired the
/// copies, which a key that is no undo or redo found on a line it acts on.
pub(super) fn name_finished(press: &mut Press<'_>, now: &Rows) {
    let ([before, files], name) = (press.files, press.name);
    let (seen, history) = (press.seen, press.history());
    let acted = |id: &str| {
        let line = |at: &Spot| line_at(before, *at).unwrap_or_default();
        history || seen.iter().any(|at| has_id(line(at), id))
    };
    for c in &mut press.said.clauses {
        let Kind::Finished(n) = &mut c.kind else {
            continue;
        };
        let (file, at) = line_named(n, now, files, name);
        let id = id_at(files, (file, at));
        assert!(id.is_some_and(|id| acted(&id)), "{n:?} finished: {name}");
        *n = [Name::Line, Name::Done][file](at + 1);
    }
}

/// The lines of the done file that carry the `id:` of the tasks of a move
/// finished: the copy an interrupted move left there, which finishing it
/// writes over: the key wrote, and after, no more lines carry each id than
/// the lines the key acted on (`seen`) did, or than carried it before. An
/// undo or a redo may leave more: it gives the files back whatever ids
/// their lines shared.
pub(super) fn finished(
    press: &Press<'_>,
    [before, after]: [&Files; 2],
) -> Vec<(usize, usize)> {
    let ids = press.said.finished(after);
    let done = |files: &Files, id: &str| -> Vec<(usize, usize)> {
        let lines = files[1].split(|b| *b == b'\n').enumerate();
        lines
            .filter(|(_, l)| has_id(l, id))
            .map(|(at, _)| (1, at))
            .collect()
    };
    let line = |at: &(usize, usize)| line_at(before, *at).unwrap_or_default();
    let mut had = Vec::new();
    for id in &ids {
        let seen = press.seen;
        let acted = seen.iter().filter(|at| has_id(line(at), id)).count();
        let (twins, was) = (done(after, id), done(before, id));
        let bound = acted.max(was.len()).max(1);
        assert!(
            before != after && (press.history() || twins.len() <= bound),
            "wrote nothing or left a twin of {id}: {twins:?}: {}",
            press.name
        );
        had.extend(was);
    }
    had
}

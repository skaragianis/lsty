//! The checks of the clauses that say a task waits for others or not, or
//! that a `dep:` would close or closed a loop. Each names tasks by the list
//! shown after the key (its rows `now`), as every message does.

use lsty_core::{
    errs::{TaskWords, lossy},
    keys::Action,
    todotxt::{Id, Line},
};

use super::{
    At, Files, Kind, Link, Name, Press, Rows, Spot,
    archived::{REOPEN, step_back},
    clip::blank,
    done_of, id_at, line_at,
    said::{Blocked, Clause, Cycle, Hinted, Then},
};
use crate::messages::words_of;

/// The lines a line links to.
type Links = fn(&Files, Spot) -> Vec<Spot>;

/// Whether the line `at` of `files` has a `dep:` on the task of `id`.
fn waits_for(files: &Files, at: Spot, id: Option<&str>) -> bool {
    let line = Line::parse(line_at(files, at).unwrap_or_default());
    id.is_some_and(|id| line.tags().deps.contains(&id.as_bytes()))
}

/// Whether the line `at` of `files` waits for the task of one of the
/// lines `of`.
pub(super) fn waits_on_one(files: &Files, at: Spot, of: &[Spot]) -> bool {
    of.iter()
        .any(|&b| waits_for(files, at, id_at(files, b).as_deref()))
}

/// The lines of `file` that carry `id:` `id`.
pub(super) fn on_file(files: &Files, file: usize, id: &[u8]) -> Vec<Spot> {
    let lines = files[file].split(|b| *b == b'\n').enumerate();
    lines
        .filter(|(_, l)| Line::parse(l).tags().id == Some(id))
        .map(|(at, _)| (file, at))
        .collect()
}

/// The lines that carry `id:` `id` in the file a `dep:` on it names:
/// todo.txt when one of its lines does, else done.txt.
pub(super) fn holders(files: &Files, id: &[u8]) -> Vec<Spot> {
    (0..files.len())
        .map(|file| on_file(files, file, id))
        .find(|held| !held.is_empty())
        .unwrap_or_default()
}

/// The line of `files` that the task `id` is found by, the only one of
/// its `holders`; an error when there are more, as it then names no task.
pub(super) fn found_by(files: &Files, id: &str) -> Result<Option<Spot>, ()> {
    match holders(files, id.as_bytes())[..] {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        _ => Err(()),
    }
}

/// The `id:` of the line `b` when it finds that very line.
fn own_id(files: &Files, b: Spot) -> Option<String> {
    id_at(files, b).filter(|id| found_by(files, id) == Ok(Some(b)))
}

/// The line a `dep:` on `id` links to: the first of its `holders`, even
/// when the id finds none of them.
fn linked(files: &Files, id: &[u8]) -> Option<Spot> {
    holders(files, id).first().copied()
}

/// The prerequisites of the line `at`, open or done, in the order of its
/// `dep:` tags: for each, the line it is `linked` to.
fn prereqs(files: &Files, at: Spot) -> Vec<Spot> {
    prereqs_of(files, line_at(files, at).unwrap_or_default())
}

/// The prerequisites a task with the text `line` has in `files`, as
/// [`prereqs`] gives them.
fn prereqs_of(files: &Files, line: &[u8]) -> Vec<Spot> {
    let line = Line::parse(line);
    let tags = line.tags();
    let deps = tags.distinct_deps().into_owned().into_iter();
    deps.filter_map(|id| linked(files, id)).collect()
}

/// Each line of `files`.
fn spots(files: &Files) -> impl Iterator<Item = Spot> {
    let count = |f: usize| files[f].split(|b| *b == b'\n').count();
    (0..2).flat_map(move |f| (0..count(f)).map(move |l| (f, l)))
}

/// Whether the line `at` of `files` is an open task.
fn open(files: &Files, at: Spot) -> bool {
    done_of(files, at) == Some(false)
}

/// The prerequisites of the open line `at` that block it: those open; none
/// for a done line, which nothing blocks.
fn open_blockers(files: &Files, at: Spot) -> Vec<Spot> {
    match line_at(files, at) {
        Some(line) if open(files, at) => open_blockers_of(files, line),
        _ => Vec::new(),
    }
}

/// The prerequisites an open task with the text `line` waits for in
/// `files`: the first line of each of its `dep:`s that is open.
pub(super) fn open_blockers_of(files: &Files, line: &[u8]) -> Vec<Spot> {
    let mut blockers = prereqs_of(files, line);
    blockers.retain(|&b| open(files, b));
    blockers
}

/// Whether the line `at` waits for an open task.
pub(super) fn blocked_at(files: &Files, at: Spot) -> bool {
    !open_blockers(files, at).is_empty()
}

/// How many links the shortest path of `links` (`prereqs` or
/// `open_blockers`) takes from the line `from` to `to`, none when no path
/// leads there.
fn distance(
    files: &Files,
    from: Spot,
    to: Spot,
    links: impl Fn(&Files, Spot) -> Vec<Spot>,
) -> Option<usize> {
    let (mut seen, mut ring) = (vec![from], vec![from]);
    for steps in 0.. {
        if ring.contains(&to) {
            return Some(steps);
        }
        let next = ring.iter().flat_map(|&b| links(files, b));
        ring = next.collect();
        ring.retain(|b| !seen.contains(b));
        seen.extend(&ring);
        if ring.is_empty() {
            return None;
        }
    }
    None
}

/// Whether a path of `links` leads from the line `from` to `to`, or
/// `from` is it.
fn reaches(files: &Files, from: Spot, to: Spot, links: Links) -> bool {
    distance(files, from, to, links).is_some()
}

/// The open prerequisites of the line `at`, in the order of its `dep:`
/// tags, from which a path leads back to it: the line is on a cycle
/// exactly when it has one.
fn links_back(files: &Files, at: Spot) -> Vec<Spot> {
    let mut blockers = open_blockers(files, at);
    blockers.retain(|&b| reaches(files, b, at, open_blockers));
    blockers
}

/// A clause that says the task `task` waits for others or not. `now`,
/// `already` (`waits`) and `no longer`, `does not` (not `waits`): its line
/// after has a `dep:` on each task named exactly when it `waits`, and its
/// line before had one exactly when it says (`had`). `stopped: waits for`:
/// its line after has the `dep:`, and it names each open task the line waits
/// for, as [`drawn`] puts them. A `now` never names its own task, and
/// its `dep:` names the task named and no other line: the `holders` of
/// the id are that task's line alone; and, for a key that is no undo or
/// redo, it closes no loop: no path of `dep:`s, through open or done tasks,
/// leads from that line back: an undo or a redo reads it on files another
/// writer may have put on a loop since, and [`no_loop_closed`] holds
/// that it closes none. An undo says the key's clause again: of its lines
/// after it and before it the other way round; its `now`, as a redo's,
/// names the task the `dep:` finds in the files it wrote.
pub(super) fn waits_on(
    press: &Press<'_>,
    now: &Rows,
    (task, names, link): (&Name, &[Name], &Link),
) {
    let (undo, key) = (press.aim == Some(Action::Undo), press.name);
    let place = |n| press.spot(n, At::After, now).1;
    // a line after the press, in the files the key's clause was true of and
    // in those it was not yet
    let sides = |at: Spot| {
        let here = Some((press.files[1], at));
        let there = press.back(at).map(|at| (press.files[0], at));
        if undo { [there, here] } else { [here, there] }
    };
    let at = place(task);
    let [then, was] = sides(at);
    let (waits, had) = match link {
        Link::Stopped(_) => {
            let said: Vec<_> = names.iter().map(place).collect();
            let want = drawn(now, open_blockers(press.files[1], at));
            assert_eq!(said, want, "{at:?} stopped: {key}");
            (true, None)
        }
        Link::Waits { waits, had } => (*waits, Some(*had)),
    };
    for w in names {
        let on = place(w);
        // `does not wait for M` is true of any M with no id: M is the task
        // the step typed after `on`, which `link` opens last.
        let typed = press.rows.last() == Some(&on);
        assert!(waits || had != Some(false) || typed, "{w:?}: {key}");
        let [to, _] = sides(on);
        let id = to.and_then(|(files, on)| id_at(files, on));
        let id = id.as_deref();
        let held = |side: Option<(&Files, Spot)>| {
            side.is_some_and(|(files, at)| waits_for(files, at, id))
        };
        assert_eq!(held(then), waits, "{w:?} and {at:?}: {key}");
        if let Some(had) = had {
            assert_eq!(held(was), had, "{w:?} before {at:?}: {key}");
        }
        if let (true, Some(false), Some((files, at)), Some((_, on))) =
            (waits, had, then, to)
        {
            now_waits(files, (at, on), id, (press.history(), key));
        }
    }
}

/// The line `at` now waits for the line `on`, by the id `id`: a `now`
/// clause, as `waits_on` reads it, an undo's and a redo's too, which alone
/// (`history`) may close a loop.
fn now_waits(
    listed: &Files,
    (at, on): (Spot, Spot),
    id: Option<&str>,
    (history, key): (bool, &str),
) {
    assert_ne!(on, at, "{at:?} now waits for itself: {key}");
    let held = id.map_or_default(|id| holders(listed, id.as_bytes()));
    assert_eq!(held, [on], "{on:?} is not the line: {key}");
    let looped = !history && reaches(listed, on, at, prereqs);
    assert!(!looped, "{at:?} now waits for {on:?} in a loop: {key}");
}

/// How a message names the task on the line `b` of `files`: by its row in
/// `now`, else by the `id:` that finds it, one lsty may write, else by its
/// line.
fn called(now: &Rows, files: &Files, b: Spot) -> Name {
    let row = now.iter().find(|(_, s)| **s == b).map(|(row, _)| *row);
    let id = own_id(files, b).filter(|id| Id::new(id).is_some());
    let line = || match (b, id) {
        (_, Some(id)) => Name::Id(id),
        ((0, at), None) => Name::Line(at + 1),
        ((_, at), None) => Name::Done(at + 1),
    };
    row.map_or_else(line, Name::Row)
}

/// The lines `spots` as a list of tasks says them: in the order of their
/// rows, those with none after them in the order they had.
fn drawn(now: &Rows, mut spots: Vec<Spot>) -> Vec<Spot> {
    let row = |b| now.iter().find(|(_, s)| **s == b).map(|(row, _)| *row);
    spots.sort_by_key(|&b| row(b).unwrap_or(usize::MAX));
    spots
}

/// A task `task` said to be blocked names each open prerequisite of its
/// line as the refused write staged it ([`Press::would`]), as [`drawn`]
/// puts them, each by its row, else as `called` has it, with its text; and
/// whether the line is on a cycle. The hint of a do (`x`, `:do`) repeats it
/// with `--ignore-blocked` over its targets, none in a selection; of a start
/// (a field, a prompt, `t`, a `.` of either of the last two), says to finish
/// what it waits for first. On a cycle, where nothing can be finished
/// first, a do's hint only repeats it ([`again`]), and `t`'s opens it
/// ([`undep`]). A text that starts one is refused as the loop.
pub(super) fn blocked(
    press: &Press<'_>,
    now: &Rows,
    task: &Name,
    said: &Blocked,
) {
    let (listed, key) = (press.would(), press.name);
    let at = press.spot(task, At::After, now).1;
    let name = |b: Spot| called(now, listed, b);
    let words = |b: Spot| {
        TaskWords::of(&Line::parse(line_at(listed, b).unwrap_or_default()))
    };
    let by = drawn(now, open_blockers(listed, at));
    let by = by.into_iter().map(|b| (name(b), words(b)));
    let back = links_back(listed, at);
    let targets = match press.aim {
        Some(Action::ToggleComplete) => Some(press.seen),
        Some(Action::Execute) if press.colon => Some(press.seen),
        _ => None,
    };
    let then = match (targets, back.is_empty()) {
        (Some(targets), acyclic) => again(press, now, (targets, at), acyclic),
        (None, false) if press.aim == Some(Action::ToggleStart) => {
            Some(undep(now, listed, at, &back))
        }
        (None, _) => Some(Then::Finish(None)),
    };
    let then = typable(then);
    let want = Blocked {
        by: by.collect(),
        cycle: !back.is_empty(),
        then,
    };
    assert!(
        *said == want,
        "{at:?} is blocked by {said:?}, not {want:?}: {key}"
    );
}

/// The hint of a do over `targets`, refused as blocked at `at`: the do
/// again ([`told`]), or, where that archives a task and leaves another line
/// of todo.txt with its `id:`, a new id for the first such task.
fn again(
    press: &Press<'_>,
    now: &Rows,
    (targets, at): (&[Spot], Spot),
    acyclic: bool,
) -> Option<Then> {
    let files = press.would();
    let name = |b: Spot| called(now, files, b);
    let told = told(press, targets, &at);
    let mut moved = match told {
        Some([]) => targets.to_vec(),
        Some(told) => told.to_vec(),
        None => vec![at],
    };
    moved.retain(|&b| {
        line_at(files, b).is_some_and(|l| !Line::parse(l).is_done())
    });
    let stays = |b: &Spot| {
        let id = id_at(files, *b);
        let held = id.map_or_default(|id| holders(files, id.as_bytes()));
        held.iter().any(|twin| !moved.contains(twin))
    };
    if let Some(&held) = moved.iter().find(|b| press.archives && stays(b)) {
        return Some(Then::NewId(name(held)));
    }
    let called = told?.iter().map(|&t| name(t)).collect();
    Some(if acyclic {
        Then::Finish(Some(called))
    } else {
        Then::Do(called)
    })
}

/// The step that takes the `dep:` on each of `on` off the line `from`: the
/// `undep`, or, as that is refused for a task whose `id:` does not find it,
/// a new id for the first such task.
fn undep(now: &Rows, files: &Files, from: Spot, on: &[Spot]) -> Then {
    let name = |b: Spot| called(now, files, b);
    if let Some(&shared) = on.iter().find(|&&b| own_id(files, b).is_none()) {
        return Then::NewId(name(shared));
    }
    let on = drawn(now, on.to_vec()).into_iter().map(name);
    Then::Undep(name(from), on.collect())
}

/// The closed line of the todo file that the links to the closed line `at`
/// lead to and a reopen of it goes over: the half an interrupted move left
/// of a line of the done file; else `at`.
fn half_of(files: &Files, at: Spot) -> Spot {
    let line = |at| Line::parse(line_at(files, at).unwrap_or_default());
    let id = id_at(files, at).filter(|_| at.0 == 1);
    let held = id.map_or_default(|id| on_file(files, 0, id.as_bytes()));
    let half = |&t: &Spot| line(t).is_done() && line(t).copy_of(&line(at));
    held.into_iter().find(half).unwrap_or(at)
}

/// `files` as they are once the lines `with` are open, and where each is
/// then: one of the done file goes to the end of the todo file.
fn opened(files: &Files, with: &[Spot]) -> (Files, Vec<Spot>) {
    let mut lines =
        [0, 1].map(|f| files[f].split(|b| *b == b'\n').collect::<Vec<_>>());
    let mut after = Vec::new();
    for &(file, at) in with {
        // without its mark, whose dates are then words of its text
        let line = lines[file][at].strip_prefix(b"x ");
        let line = line.unwrap_or(lines[file][at]);
        if file == 0 {
            lines[0][at] = line;
            after.push((0, at));
        } else {
            lines[1][at] = b"";
            after.push((0, lines[0].len()));
            lines[0].push(line);
        }
    }
    (lines.map(|l| l.join(&b'\n')), after)
}

/// The steps that open the loop the closed line `at` of `files` would be on
/// once open: the `undep` of it on the first task it leaves by, or, for a
/// line of the done file, of a task of the loop that waits for it, which
/// takes off each other `dep:` that keeps that one on a loop. `None` when it
/// would be on none.
fn cuts(press: &Press<'_>, now: &Rows, at: Spot) -> Option<Vec<Then>> {
    let files = press.files[1];
    let at = half_of(files, at);
    let (open, there) = opened(files, &[at]);
    let first = *links_back(&open, there[0]).first()?;
    let step = |from, on: &[Spot]| typable(Some(undep(now, files, from, on)));
    if at.0 == 0 {
        return Some(step(at, &[first]).into_iter().collect());
    }
    let steps = spots(files).filter_map(|from| {
        let on_loop = links_back(&open, from).contains(&there[0]);
        let mut on = links_back(files, from);
        on.push(at);
        on_loop.then(|| step(from, &on)).flatten()
    });
    Some(steps.collect())
}

/// Whether the hint after `c`, the closed `task` a reopen would put on a
/// loop, is one of the [`cuts`] of it, or none where there are none; `None`
/// for a task it would put on no loop. A task passed over beside others that
/// an open one waits for has no hint, proven or not.
pub(super) fn cut_held(
    c: &Clause,
    press: &Press<'_>,
    now: &Rows,
    task: Spot,
) -> Option<bool> {
    let beside = matches!(c.kind, Kind::Echo(_)) && press.seen.len() > 1;
    let unsaid = beside && c.hint.is_none();
    if unsaid && waited(press.files[1], &[task]) {
        return Some(true);
    }
    let cuts = cuts(press, now, task)?;
    Some(match &c.hint {
        Some(Hinted::Cut(then)) => cuts.contains(then),
        Some(Hinted::Step) => cuts.contains(&Then::Step),
        hint => hint.is_none() && cuts.is_empty(),
    })
}

/// Whether the product proves that the closed lines `with` of `files` all
/// reopen together, none then on a loop; `None` when they do not, or the
/// `task` is none of them.
pub(super) fn reopened(
    files: &Files,
    task: Spot,
    with: &[Spot],
) -> Option<bool> {
    let lines: Vec<Spot> = with.iter().map(|&at| half_of(files, at)).collect();
    let (open, lines) = opened(files, &lines);
    let together = with.contains(&task)
        && with.iter().all(|&at| step_back(files, at, with) == REOPEN)
        && lines.iter().all(|&at| links_back(&open, at).is_empty());
    together.then(|| !unsure(files, with))
}

/// Whether the product need not prove that the closed lines `with` would be
/// on no loop once all of them are open: a line waits for one of them, or
/// two of the done file have one id that a line of the todo file has too.
fn unsure(files: &Files, with: &[Spot]) -> bool {
    let ids = with.iter().filter(|at| at.0 == 1);
    let ids: Vec<_> = ids.filter_map(|&at| id_at(files, at)).collect();
    let twice = |id: &&_| ids.iter().filter(|other| other == id).count() > 1;
    let mut twins = ids.iter().filter(twice);
    twins.any(|id| !on_file(files, 0, id.as_bytes()).is_empty())
        || waited(files, with)
}

/// Whether an open line of `files`, or one of the closed lines `with`, waits
/// for one of these: no loop, but no proof of none by one look at each link
/// either.
fn waited(files: &Files, with: &[Spot]) -> bool {
    let with: Vec<Spot> = with.iter().map(|&at| half_of(files, at)).collect();
    let (open, with) = opened(files, &with);
    let mut waiting = spots(&open).flat_map(|at| open_blockers(&open, at));
    waiting.any(|b| with.contains(&b))
}

/// `then`, or, where it would name a task by its line, which no command
/// does, the step that shows it.
fn typable(then: Option<Then>) -> Option<Then> {
    let line = |n: &Name| matches!(n, Name::Line(_));
    let lost = match &then {
        Some(Then::Finish(Some(names)) | Then::Do(names)) => {
            names.iter().any(line)
        }
        Some(Then::Undep(task, on)) => line(task) || on.iter().any(line),
        Some(Then::NewId(name)) => line(name),
        _ => false,
    };
    if lost { Some(Then::Step) } else { then }
}

/// The tasks the hint of a do over `targets`, refused as blocked at `at`,
/// names: each, where none is archived; else `at` alone, as `passing`
/// chooses; over a selection none, or no hint at all for a task alone.
fn told<'a>(
    press: &Press<'_>,
    targets: &'a [Spot],
    at: &'a Spot,
) -> Option<&'a [Spot]> {
    let finishes = |&(file, _): &Spot| file == 0;
    match (press.said.selected, targets.iter().all(finishes)) {
        (true, true) => Some(&[]),
        (true, false) => None,
        (false, true) => Some(targets),
        (false, false) => Some(std::slice::from_ref(at)),
    }
}

/// Whether the key is a `:dep` that asks for the first link of the path
/// `at`: from a line typed before `on` to the last of those it acted on.
fn asks_for(press: &Press<'_>, at: &[Spot]) -> bool {
    match (press.seen, at) {
        ([waiting @ .., on], [first, to, ..]) => {
            press.colon && on == to && waiting.contains(first)
        }
        _ => false,
    }
}

/// A refusal of a write that would leave a loop names a path of tasks that
/// starts on the task `first` it is said of and ends on it, each link a
/// `dep:` in order and no path back shorter; it wrote nothing. A `:dep`
/// refuses before it stages its link: the first link is the one it
/// [`asks_for`], and the others are in the files. Any other loop is in the
/// files the write staged ([`Press::staged`]), and of the key's doing: the
/// `id:` of its first task named another line before, or the key wrote that
/// task, one it acted on, and gave it an `id:` or a `dep:`, or the loop is
/// of open tasks ([`staged_loop`]).
pub(super) fn cycle_in(
    press: &Press<'_>,
    now: &Rows,
    (first, path): (Option<&Name>, &[Name]),
) {
    let ([before, after], key) = (press.files, press.name);
    assert_eq!(before, after, "a refused cycle wrote: {key}");
    let ends = [path.first(), path.last()];
    assert_eq!(ends, [first; 2], "{path:?} is no cycle: {key}");
    let spot = |n| read_at(press, now, n);
    let read: Vec<_> = path.iter().map(spot).collect();
    let at: Vec<_> = read.iter().copied().flatten().collect();
    if at.len() < path.len() || !asks_for(press, &at) {
        return staged_loop(press, path, &read);
    }
    let mut links = at[1..].windows(2);
    let held = links.all(|l| prereqs(before, l[0]).contains(&l[1]));
    assert!(held, "{path:?} is not in the files: {key}");
    let size = distance(before, at[1], at[0], prereqs).map(|d| d + 2);
    assert_eq!(Some(at.len()), size, "{path:?} is not shortest: {key}");
}

/// A link by its line and the id it is on.
pub(super) type IdOn<'p> = (Spot, &'p str);

/// A link a paste says it left off.
struct LeftOff<'p> {
    /// The loop said of it; or, where that is not named, its line and the one
    /// it leads to, unless that is a copy, whose id no clause says.
    at: Vec<Spot>,
    named: bool,
    id: &'p str,
}

/// The links a paste says it left off, each by its line and the id of the
/// line yanked. The files it wrote have none of them, and the `dep:` on its id
/// is said not restored. One is said with its loop, which starts with it and
/// is a shortest one of these files with them all; each other is on one too.
/// A link to a copy leaves the loops unchecked.
pub(super) fn left_off<'p>(press: &'p Press<'_>, now: &Rows) -> Vec<IdOn<'p>> {
    let key = press.name;
    let put_in = |id: &str| {
        let [had, has] = press.files.map(|f| linked(f, id.as_bytes()));
        has.filter(|_| had.is_none())
    };
    let clauses = &press.said.clauses;
    let links = clauses.iter().filter_map(|c| {
        let Kind::LeftOff(path, id) = &c.kind else {
            return None;
        };
        let at = path.iter().map(|n| press.spot(n, At::After, now).1);
        let named = path.len() > 1;
        let to = put_in(id).filter(|_| !named);
        let at = at.chain(to).collect();
        Some(LeftOff { at, named, id })
    });
    let links: Vec<_> = links.collect();
    let named = links.iter().filter(|l| l.named).count();
    assert_eq!(named, links.len().min(1), "loops named: {key}");
    for LeftOff { at, id, .. } in &links {
        let told =
            |c: &Clause| matches!(&c.kind, Kind::Unrestored(i) if i == id);
        let told = clauses.iter().any(told);
        assert!(told, "{id} is not said unrestored: {key}");
        let wrote = prereqs(press.files[1], at[0]);
        let wrote = at.get(1).is_some_and(|to| wrote.contains(to));
        assert!(!wrote, "{at:?} is not left off: {key}");
    }
    if links.iter().all(|l| l.at.len() > 1) {
        for l in &links {
            on_loop(press, l, &links);
        }
    }
    links.iter().map(|l| (l.at[0], l.id)).collect()
}

/// Checks the loop of the link `l`, one of `all` those left off.
fn on_loop(press: &Press<'_>, l: &LeftOff<'_>, all: &[LeftOff<'_>]) {
    let (files, key, at) = (press.files[1], press.name, &l.at);
    let links = |files: &Files, from| -> Vec<Spot> {
        let more = all.iter().filter(|l| l.at[0] == from).map(|l| l.at[1]);
        prereqs(files, from).into_iter().chain(more).collect()
    };
    let size = distance(files, at[1], at[0], links).map(|d| d + 2);
    if !l.named {
        assert!(size.is_some(), "{at:?} would be on no loop: {key}");
        return;
    }
    assert_eq!(at.first(), at.last(), "{at:?} is no loop: {key}");
    let held = at.windows(2).all(|l| links(files, l[0]).contains(&l[1]));
    assert!(held, "{at:?} would be no loop: {key}");
    assert_eq!(Some(at.len()), size, "{at:?} is not shortest: {key}");
}

/// What a refusal says of the loop `said` past its path: that it is there
/// when the files hold each of its links, and the step that opens it: the
/// first task of the todo file to hold its link, off each task it waits for
/// that leads back to it. A paste takes any link they hold, another write
/// only one with each link before it held; a `:dep`, an undo and a redo say
/// none.
pub(super) fn cycle_opens(press: &Press<'_>, now: &Rows, said: &Cycle) {
    let (files, key) = (press.files[0], press.name);
    let spot = |n| read_at(press, now, n);
    let at: Vec<_> = said.path.iter().map(spot).collect();
    // the links of the path the files hold, each to the line its id leads
    // to there, which a twin on the path may take over from
    let held = |l: &[Option<Spot>]| {
        let (from, to) = l[0].zip(l[1])?;
        let to = linked(files, id_at(files, to)?.as_bytes())?;
        prereqs(files, from).contains(&to).then_some((from, to))
    };
    let links = at.windows(2).map(held);
    let mut ends = links.clone().zip(&at[1..]);
    let there = ends.all(|(l, &end)| l.is_some_and(|(_, to)| Some(to) == end));
    assert_eq!(said.there, there, "{said:?}: {key}");
    let in_todo = |l: &(Spot, Spot)| l.0.0 == 0;
    let read: Vec<_> = at.iter().copied().flatten().collect();
    let link = if press.history() || asks_for(press, &read) {
        None
    } else if pastes(press) {
        links.flatten().find(in_todo)
    } else {
        links.map_while(|l| l).find(in_todo)
    };
    let then = link.map(|(from, to)| {
        let mut on = links_back(files, from);
        if !on.contains(&to) {
            on.push(to);
        }
        undep(now, files, from, &on)
    });
    let then = typable(then);
    assert_eq!(said.then, then, "{said:?}: {key}");
}

/// The line a refusal names `n` by; none for one the refused write would
/// have added, named by its words.
fn read_at(press: &Press<'_>, now: &Rows, n: &Name) -> Option<Spot> {
    let read = !matches!(n, Name::Words(_));
    read.then(|| press.spot(n, At::After, now).1)
}

/// The lines of the files `staged` with the words `n`, cut short as a
/// message cuts them.
fn worded(staged: &Files, n: &Name) -> Vec<Spot> {
    let words =
        |at| words_of(&Line::parse(line_at(staged, at).unwrap_or_default()));
    spots(staged)
        .filter(|&at| *n == Name::Words(words(at)))
        .collect()
}

/// Where the line `on` of the files `before` is in those a write `staged`:
/// where it was, or moved with its text or, to the other file or by lines
/// added to its own, with its id;
/// nowhere when only a line that came from another place is where it was.
/// Where any line of its text is when the write kept as many of them
/// ([`as_many`]).
/// A blank line is no task and has no text to move with: it stands where it
/// was, or nowhere, whatever blank lines the write put elsewhere.
fn stands([before, staged]: [&Files; 2], on: Spot) -> Vec<Spot> {
    if let Some(same) = as_many([before, staged], on) {
        return same;
    }
    let read = line_at(before, on);
    if line_at(staged, on) == read {
        return vec![on];
    }
    let task = read.is_some_and(|l| !blank(l));
    let moved = |&to: &Spot| {
        let line = line_at(staged, to);
        let with_id = || took_id([before, staged], on, to);
        line != line_at(before, to) && (task && line == read || with_id())
    };
    let to: Vec<_> = spots(staged).filter(moved).collect();
    if to.is_empty() && !came([before, staged], on) {
        vec![on]
    } else {
        to
    }
}

/// The lines of the files `staged` with the text of the task `on` of
/// `before`, when the write kept as many of them: they stand for each other,
/// as a move of one past another changes no line.
fn as_many([before, staged]: [&Files; 2], on: Spot) -> Option<Vec<Spot>> {
    let read = line_at(before, on).filter(|l| !blank(l));
    let same = |files| {
        let held = |&at: &Spot| line_at(files, at) == read;
        spots(files).filter(held).collect::<Vec<_>>()
    };
    let has = same(staged);
    (read.is_some() && same(before).len() == has.len()).then_some(has)
}

/// Whether the line `to` of the files `staged` has the id the line `on` of
/// `before` had, in the other file or in one lines were added to.
fn took_id([before, staged]: [&Files; 2], on: Spot, to: Spot) -> bool {
    let count = |files| spots(files).filter(|s| s.0 == on.0).count();
    let apart = to.0 != on.0 || count(staged) > count(before);
    let id = id_at(before, on);
    apart && id.is_some() && id_at(staged, to) == id
}

/// Whether the line `to` of the files `staged` came from another place of
/// `before`, which no longer holds it. In a file of as many lines as before,
/// none came: it was rewritten in place.
fn came([before, staged]: [&Files; 2], to: Spot) -> bool {
    let held = |files| spots(files).filter(|s| s.0 == to.0).count();
    let left = |from| {
        let line = line_at(before, from);
        line == line_at(staged, to) && line != line_at(staged, from)
    };
    held(before) != held(staged) && spots(before).any(left)
}

/// Whether the line `to` of the files `staged` has an `id:` or a `dep:` that
/// the line `on` of `before` has not.
fn gained([before, staged]: [&Files; 2], on: Spot, to: Spot) -> bool {
    let [had, has] = [line_at(before, on), line_at(staged, to)]
        .map(|line| Line::parse(line.unwrap_or_default()));
    let (had, has) = (had.tags(), has.tags());
    has.id.is_some() && has.id != had.id
        || has.deps.iter().any(|dep| !had.deps.contains(dep))
}

/// Whether the key pastes.
fn pastes(press: &Press<'_>) -> bool {
    matches!(press.aim, Some(Action::PasteBelow | Action::PasteAbove))
}

/// Whether the key adds a task no list shows: a paste, the commit of a new
/// task it refused, or an undo or a redo, which may put one back.
fn adds(press: &Press<'_>) -> bool {
    pastes(press) || press.draft.is_some() || press.history()
}

/// The lines of the files `staged` in the first of the places `path` that a
/// loop through a line in each of them leads back to.
fn rings(staged: &Files, path: &[Vec<Spot>]) -> Vec<Spot> {
    let mut loops = path[0].clone();
    loops.retain(|&first| {
        let mut ring = vec![first];
        for on in &path[1..] {
            ring = ring.iter().flat_map(|&b| prereqs(staged, b)).collect();
            ring.retain(|b| on.contains(b));
        }
        ring.contains(&first)
    });
    loops
}

/// The path `path`, of the lines `at` as read, is a loop of the files the
/// write staged, and of the key's doing, as [`cycle_in`] has it.
fn staged_loop(press: &Press<'_>, path: &[Name], at: &[Option<Spot>]) {
    let (before, key) = (press.files[0], press.name);
    let staged = press.staged.unwrap_or_else(|| panic!("no staging: {key}"));
    let places = |(n, on): (&Name, &Option<Spot>)| {
        on.map_or_else(|| worded(staged, n), |on| stands([before, staged], on))
    };
    let on_path: Vec<_> = path.iter().zip(at).map(places).collect();
    let mut loops = rings(staged, &on_path);
    assert!(!loops.is_empty(), "{at:?} is not staged: {key}");
    let shortest = |first: Spot, links: Links| {
        let next = links(staged, first).into_iter();
        let back = next.filter_map(|b| distance(staged, b, first, links));
        back.min().map(|d| d + 2) == Some(at.len())
    };
    loops.retain(|&first| shortest(first, prereqs));
    assert!(!loops.is_empty(), "{at:?} is not shortest: {key}");
    // one a paste or a new task adds, or an undo or a redo puts back, is
    // its own; one read, a paste, an undo or a redo may write past those
    // acted on
    let Some(on) = at[0] else {
        return assert!(adds(press), "{path:?} is not the key's: {key}");
    };
    let acted = press.seen.contains(&on) || pastes(press) || press.history();
    let read = line_at(before, on);
    loops.retain(|&first| {
        let wrote = line_at(staged, first) != read
            && (gained([before, staged], on, first)
                || shortest(first, open_blockers));
        let id = id_at(staged, first).unwrap_or_default();
        let led = linked(before, id.as_bytes());
        wrote && acted || led.is_some_and(|led| led != on)
    });
    assert!(!loops.is_empty(), "{at:?} is not the key's: {key}");
}

/// A `dep:` of a line with an `id:`: that id, the dep's, the line, and the
/// first line with the dep's id, if any.
type IdLink = (String, String, Spot, Option<Spot>);

/// The `dep:` links of `files` from each line with an `id:`.
fn id_links(files: &Files) -> Vec<IdLink> {
    let with_ids = spots(files).filter_map(|at| Some((id_at(files, at)?, at)));
    let links = |(id, at): (String, Spot)| {
        let line = Line::parse(line_at(files, at).unwrap_or_default());
        let tags = line.tags();
        let deps = tags.distinct_deps().into_owned().into_iter();
        let links = deps.map(|d| (id.clone(), lossy(d), at, linked(files, d)));
        links.collect::<Vec<_>>()
    };
    with_ids.flat_map(links).collect()
}

/// The key brought in no link that closes a loop. A link is from a line with
/// an `id:` to the first line of its `dep:`; the key brought it in when:
/// - both lines are open, the first of todo.txt, a path of open
///   prerequisites leads back, and before the key no open line with that
///   `id:` had an open link by that `dep:`; or
/// - a line had that `id:` before the key and no line with it had that
///   `dep:` token, and a path of prerequisites, open or done, leads back.
///
/// A link whose `dep:` only found another line with its id, as a twin
/// deleted makes it, is not asked for: the files tell no line from its
/// twin across a key.
pub(super) fn no_loop_closed(press: &Press<'_>) {
    let [before, after] = press.files;
    let links = id_links(before);
    let pair = |(id, d, ..): &IdLink| (id.clone(), d.clone());
    let was_open = |l: &&IdLink| open_link(before, l);
    let had: Vec<_> = links.iter().map(pair).collect();
    let open_had: Vec<_> = links.iter().filter(was_open).map(pair).collect();
    for (id, d, from, to) in id_links(after) {
        let Some(to) = to else { continue };
        let held = !holders(before, id.as_bytes()).is_empty();
        let link = (id, d);
        let reopened = !open_had.contains(&link) && open_loop(after, from, to);
        let typed =
            held && !had.contains(&link) && reaches(after, to, from, prereqs);
        assert!(
            !typed && !reopened,
            "a loop came in, {from:?} → {to:?}: {}",
            press.name
        );
    }
}

/// Whether both lines of `link` are open lines of `files`.
fn open_link(files: &Files, &(_, _, from, to): &IdLink) -> bool {
    open(files, from) && to.is_some_and(|to| open(files, to))
}

/// Whether the link from the line `from` to `to` is of open lines, the
/// first of todo.txt, and a path of open prerequisites leads back.
fn open_loop(files: &Files, from: Spot, to: Spot) -> bool {
    from.0 == 0
        && open(files, from)
        && open(files, to)
        && reaches(files, to, from, open_blockers)
}

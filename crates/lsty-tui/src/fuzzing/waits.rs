//! The checks of the clauses that say a task waits for others or not, or
//! that a `dep:` would close or closed a loop. Each names tasks by the list
//! shown after the key (its rows `now`), as every message does.

use lsty_core::{errs::TaskWords, keys::Action, todotxt::Line};

use super::{
    At, Files, Link, Name, Press, Rows, Spot, done_of, id_at, line_at,
    said::{Blocked, Then},
};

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

/// The lines that carry `id:` `id` in the file a `dep:` on it names:
/// todo.txt when one of its lines does, else done.txt.
pub(super) fn holders(files: &Files, id: &[u8]) -> Vec<Spot> {
    let in_file = |file: usize| {
        let lines = files[file].split(|b| *b == b'\n').enumerate();
        lines
            .filter(|(_, l)| Line::parse(l).tags().id == Some(id))
            .map(|(at, _)| (file, at))
            .collect::<Vec<_>>()
    };
    (0..files.len())
        .map(in_file)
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
    links: Links,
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
/// its line after has the `dep:`. A `now` never names its own task, and
/// its `dep:` names the task named and no other line: the `holders` of
/// the id are that task's line alone; and, for a key that is no undo or
/// redo, it closes no loop: no path of `dep:`s, through open or done tasks,
/// leads from that line back: an undo or a redo reads it on files another
/// writer may have put on a loop since, and [`loops_said`] holds what it
/// says of one. An undo says the key's clause again: of its lines after it
/// and before it the other way round; its `now`, as a redo's, names the
/// task the `dep:` finds in the files it wrote.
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
        Link::Stopped(_) => (true, None),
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
/// `now`, else by the `id:` that finds it, else by its line.
fn called(now: &Rows, files: &Files, b: Spot) -> Name {
    let row = now.iter().find(|(_, s)| **s == b).map(|(row, _)| *row);
    let id = id_at(files, b).filter(|id| found_by(files, id) == Ok(Some(b)));
    let line = || match (b, id) {
        (_, Some(id)) => Name::Id(id),
        ((0, at), None) => Name::Line(at + 1),
        ((_, at), None) => Name::Done(at + 1),
    };
    row.map_or_else(line, Name::Row)
}

/// A task `task` said to be blocked names each open prerequisite of its
/// line as the refused write staged it ([`Press::would`]), in the
/// order of its `dep:` tags, each by its row, else as
/// `called` has it, with its text; and whether the line is on a cycle. The
/// hint of a do (`x`, `:do`) repeats it with `--ignore-blocked` over its
/// targets, none in a selection; of a start (a field, a prompt, `t`, a `.`
/// of either of the last two), says to finish what it waits for first. On
/// a cycle, where nothing can be finished
/// first, a do's hint only repeats it, `t`'s takes off the `dep:` on each
/// prerequisite that leads back, and a text's says to write it unstarted.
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
    let by = open_blockers(listed, at)
        .into_iter()
        .map(|b| (name(b), words(b)));
    let back = links_back(listed, at);
    let targets = match press.aim {
        Some(Action::ToggleComplete) => Some(press.seen),
        Some(Action::Execute) if press.colon => Some(press.seen),
        _ => None,
    };
    let then = match (targets, back.is_empty()) {
        (Some(targets), acyclic) => told(press, targets, &at).map(|told| {
            let called = told.iter().map(|&t| name(t)).collect();
            if acyclic {
                Then::Finish(Some(called))
            } else {
                Then::Do(called)
            }
        }),
        (None, false) if press.aim == Some(Action::ToggleStart) => {
            let on = back.iter().map(|&b| name(b));
            Some(Then::Undep(name(at), on.collect()))
        }
        (None, false) => Some(Then::Unstarted),
        (None, true) => Some(Then::Finish(None)),
    };
    let then = typable(then, press.escapes);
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

/// `then`, or, where it would name a task by its line, which no command
/// does, the step that shows it.
fn typable(then: Option<Then>, escapes: usize) -> Option<Then> {
    let line = |n: &Name| matches!(n, Name::Line(_));
    let lost = match &then {
        Some(Then::Finish(Some(names)) | Then::Do(names)) => {
            names.iter().any(line)
        }
        Some(Then::Undep(task, on)) => line(task) || on.iter().any(line),
        _ => false,
    };
    if lost {
        Some(Then::Step(escapes))
    } else {
        then
    }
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
    let spot = |n| press.spot(n, At::After, now).1;
    let at: Vec<_> = path.iter().map(spot).collect();
    if !asks_for(press, &at) {
        return staged_loop(press, &at);
    }
    let mut links = at[1..].windows(2);
    let held = links.all(|l| prereqs(before, l[0]).contains(&l[1]));
    assert!(held, "{path:?} is not in the files: {key}");
    let size = distance(before, at[1], at[0], prereqs).map(|d| d + 2);
    assert_eq!(Some(at.len()), size, "{path:?} is not shortest: {key}");
}

/// Where the line `on` of the files `before` is in those a write `staged`:
/// where it was, or moved with its text or, to the other file, with its id;
/// nowhere when only a line that came from another place is where it was.
fn stands([before, staged]: [&Files; 2], on: Spot) -> Vec<Spot> {
    let (read, id) = (line_at(before, on), id_at(before, on));
    if line_at(staged, on) == read {
        return vec![on];
    }
    let moved = |&to: &Spot| {
        let line = line_at(staged, to);
        let with_id = to.0 != on.0 && id.is_some() && id_at(staged, to) == id;
        line != line_at(before, to) && (line == read || with_id)
    };
    let to: Vec<_> = spots(staged).filter(moved).collect();
    if to.is_empty() && !came([before, staged], on) {
        vec![on]
    } else {
        to
    }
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

/// The path `at`, of lines as read, is a loop of the files the write staged,
/// and of the key's doing, as [`cycle_in`] has it.
fn staged_loop(press: &Press<'_>, at: &[Spot]) {
    let (before, key) = (press.files[0], press.name);
    let staged = press.staged.unwrap_or_else(|| panic!("no staging: {key}"));
    let mut loops = stands([before, staged], at[0]);
    loops.retain(|&first| {
        let mut ring = vec![first];
        for &on in &at[1..] {
            ring = ring.iter().flat_map(|&b| prereqs(staged, b)).collect();
            ring.retain(|b| stands([before, staged], on).contains(b));
        }
        ring.contains(&first)
    });
    assert!(!loops.is_empty(), "{at:?} is not staged: {key}");
    let shortest = |first: Spot, links: Links| {
        let next = links(staged, first).into_iter();
        let back = next.filter_map(|b| distance(staged, b, first, links));
        back.min().map(|d| d + 2) == Some(at.len())
    };
    loops.retain(|&first| shortest(first, prereqs));
    assert!(!loops.is_empty(), "{at:?} is not shortest: {key}");
    let read = line_at(before, at[0]);
    loops.retain(|&first| {
        let wrote = line_at(staged, first) != read
            && (gained([before, staged], at[0], first)
                || shortest(first, open_blockers));
        let id = id_at(staged, first).unwrap_or_default();
        let led = linked(before, id.as_bytes());
        wrote && press.seen.contains(&at[0])
            || led.is_some_and(|led| led != at[0])
    });
    assert!(!loops.is_empty(), "{at:?} is not the key's: {key}");
}

/// A loop the key brought in names a path back to its first task, each
/// link a `dep:` of the files after the key that names the next line
/// first (its `holders`). The lines of the path.
pub(super) fn loop_in(
    press: &Press<'_>,
    now: &Rows,
    path: &[Name],
) -> Vec<Spot> {
    let (listed, key) = (press.files[1], press.name);
    let at: Vec<_> = path
        .iter()
        .map(|n| press.spot(n, At::After, now).1)
        .collect();
    assert_eq!(at.first(), at.last(), "{path:?} is no loop: {key}");
    for (from, to) in at.iter().zip(&at[1..]) {
        let mut next = prereqs(listed, *from).into_iter();
        assert!(next.any(|b| b == *to), "{path:?}: {key}");
    }
    at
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
        let lossy = |d: &[u8]| String::from_utf8_lossy(d).into_owned();
        let links = deps.map(|d| (id.clone(), lossy(d), at, linked(files, d)));
        links.collect::<Vec<_>>()
    };
    with_ids.flat_map(links).collect()
}

/// Each link the key brought in that closes a loop is on a path a Loop
/// clause says (`paths`, their lines), its two lines one after the other,
/// and that path is a shortest loop through the link. `brought_in` holds
/// the paths said to the links.
/// A link is from a line with an `id:` to the first line of its `dep:`;
/// it is brought in when:
/// - both lines are open, the first of todo.txt, a path of open
///   prerequisites leads back, and before the key no open line with that
///   `id:` had an open link by that `dep:`: the path that says it is of
///   open lines only; or
/// - a line had that `id:` before the key and no line with it had that
///   `dep:` token, and a path of prerequisites, open or done, leads back.
///
/// A link whose `dep:` only found another line with its id, as a twin
/// deleted makes it, is not asked for: the files tell no line from its
/// twin across a key.
pub(super) fn loops_said(press: &Press<'_>, paths: &[Vec<Spot>]) {
    let [before, after] = press.files;
    let links = id_links(before);
    let pair = |(id, d, ..): &IdLink| (id.clone(), d.clone());
    let was_open = |l: &&IdLink| open_link(before, l);
    let had: Vec<_> = links.iter().map(pair).collect();
    let open_had: Vec<_> = links.iter().filter(was_open).map(pair).collect();
    let mut new = Vec::new();
    for (id, d, from, to) in id_links(after) {
        let Some(to) = to else { continue };
        let held = !holders(before, id.as_bytes()).is_empty();
        let link = (id, d);
        let maybe = may_be_new(press.files, &link, &open_had);
        new.extend(maybe.then_some((from, to)));
        let reopened = !open_had.contains(&link) && open_loop(after, from, to);
        let typed =
            held && !had.contains(&link) && reaches(after, to, from, prereqs);
        let said = said_in(paths, after, (from, to), reopened);
        assert!(
            said || !typed && !reopened,
            "a loop came in unsaid, {from:?} → {to:?}: {}",
            press.name
        );
    }
    brought_in(press, paths, &new);
}

/// Each path a Loop clause says (`paths`) has a link the key may have
/// brought in (`new`, as `may_be_new` has it).
fn brought_in(press: &Press<'_>, paths: &[Vec<Spot>], new: &[(Spot, Spot)]) {
    for path in paths {
        let brought = path.windows(2).any(|w| new.contains(&(w[0], w[1])));
        assert!(brought, "{path:?} brought in no link: {}", press.name);
    }
}

/// Whether the key may have brought in `link`: no open line with its
/// `id:` had an open link by its `dep:` before the key (`open_had`), or
/// either id has a twin before or after it, as the files tell no line from
/// its twin across a key.
fn may_be_new(
    files: [&Files; 2],
    link: &(String, String),
    open_had: &[(String, String)],
) -> bool {
    let twinned = |id: &&String| {
        files.iter().any(|f| holders(f, id.as_bytes()).len() > 1)
    };
    !open_had.contains(link) || [&link.0, &link.1].iter().any(twinned)
}

/// Whether both lines of `link` are open lines of `files`.
fn open_link(files: &Files, &(_, _, from, to): &IdLink) -> bool {
    open(files, from) && to.is_some_and(|to| open(files, to))
}

/// Whether the link from the line `from` to `to` is on a path of `paths`
/// as short as the shortest loop through it: of open lines of `files`
/// only, when `open_only`.
fn said_in(
    paths: &[Vec<Spot>],
    files: &Files,
    (from, to): (Spot, Spot),
    open_only: bool,
) -> bool {
    let links: Links = if open_only { open_blockers } else { prereqs };
    let all_open = |p: &Vec<Spot>| p.iter().all(|&at| open(files, at));
    let size = distance(files, to, from, links).map(|d| d + 2);
    let on = |p: &&Vec<Spot>| p.windows(2).any(|w| w == [from, to]);
    let mut on = paths.iter().filter(on);
    on.any(|p| Some(p.len()) == size && (!open_only || all_open(p)))
}

/// Whether the link from the line `from` to `to` is of open lines, the
/// first of todo.txt, and a path of open prerequisites leads back.
fn open_loop(files: &Files, from: Spot, to: Spot) -> bool {
    from.0 == 0
        && open(files, from)
        && open(files, to)
        && reaches(files, to, from, open_blockers)
}

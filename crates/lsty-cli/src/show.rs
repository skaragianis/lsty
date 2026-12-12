//! `lsty show REFS…`: tasks, each with the facts about it.

use std::{os::unix::ffi::OsStrExt as _, path::Path};

use lsty_core::{
    errs::{self, Notice, Result},
    links::{Link, LinkedFile, links},
    list::{Snapshot, State, Task, TaskId},
    ops::{Landing, Target, resolve},
    todotxt::{Kind, is_structural},
};

use crate::{
    commands::Call,
    output::{Field, Output},
    parse::{Hide, Opt},
    read::{Numbers, list_line, text_lines},
    task_json::rec_text,
};

/// `lsty show`: every task named, in the order named and each once, and
/// the warnings, with a blank line between them; a reference that fails
/// shows nothing.
pub(crate) fn show(call: &Call<'_>) -> Result<Output> {
    let targets = call.refs(&call.parsed.args)?;
    let snap = call.load()?;
    let numbers = call.numbers(&snap);
    let landing = call.ops.aim.map(|from| Landing::of(from, &snap));
    let tasks = match named(&snap, landing.as_ref(), &targets) {
        Ok(tasks) => tasks,
        Err(e) => {
            // What is there now is what the error names.
            call.ops.give_back(snap);
            return Err(e);
        }
    };
    let warned = snap.warnings_for(tasks.iter().copied());
    let messages: Vec<String> =
        warned.iter().map(|m| errs::lossy(&m.cli())).collect();
    Ok(Output::either(
        call.json(),
        || {
            vec![
                Field::new("tasks", call.task_json(&snap).objects(&tasks)),
                Field::strs("messages", &messages),
            ]
        },
        || {
            if call.has(Opt::Raw) {
                return tasks
                    .iter()
                    .map(|&t| snap.line(t).raw().to_vec())
                    .collect();
            }
            let mut blocks: Vec<Vec<Vec<u8>>> = tasks
                .iter()
                .map(|&task| {
                    let hide = Hide::default();
                    let numbers = numbers.as_ref();
                    let head =
                        list_line(&call.paint, &snap, task, hide, numbers);
                    let facts = facts(call, &snap, task, numbers);
                    let facts = text_lines(&call.paint, facts.iter());
                    std::iter::once(head).chain(facts).collect()
                })
                .collect();
            if !messages.is_empty() {
                blocks
                    .push(text_lines(&call.paint, messages.iter()).collect());
            }
            blocks.join(&Vec::new())
        },
    ))
}

/// The tasks the `targets` name, each once, in the order named.
fn named<'s>(
    snap: &'s Snapshot,
    landing: Option<&Landing>,
    targets: &[Target],
) -> Result<Vec<&'s Task>> {
    let mut tasks: Vec<&Task> = Vec::new();
    for target in targets {
        let task = resolve(snap, &*target.landed(landing)?)?;
        if !tasks.iter().any(|t| t.task_id() == task.task_id()) {
            tasks.push(task);
        }
    }
    Ok(tasks)
}

/// A fact as an indented line made of `parts`.
fn fact(parts: &[&[u8]]) -> Vec<u8> {
    let len: usize = parts.iter().map(|part| part.len()).sum();
    let mut line = Vec::with_capacity(2 + len);
    line.extend_from_slice(b"  ");
    for part in parts {
        line.extend_from_slice(part);
    }
    line
}

/// A fact as a line: `label: value`.
fn labelled(label: &str, value: &[u8]) -> Vec<u8> {
    fact(&[label.as_bytes(), b": ", value])
}

fn facts(
    call: &Call<'_>,
    snap: &Snapshot,
    task: &Task,
    numbers: Option<&Numbers>,
) -> Vec<Vec<u8>> {
    let line = snap.line(task);
    let tags = line.tags();
    let mut facts = vec![
        labelled("text", &line.text()),
        labelled("state", task.state_word().as_bytes()),
    ];
    let mut maybe = |label: &str, value: Option<&[u8]>| {
        if let Some(value) = value {
            facts.push(labelled(label, value));
        }
    };
    let pri = line.effective_priority().map(|p| [p.letter()]);
    maybe("priority", pri.as_ref().map(<[u8; 1]>::as_slice));
    maybe("created", line.created().map(str::as_bytes));
    maybe("completed", line.completed().map(str::as_bytes));
    maybe("due", tags.due.map(str::as_bytes));
    let threshold = tags.threshold.map(|t| task.threshold_text(t));
    maybe("t", threshold.as_deref().map(str::as_bytes));
    maybe("rec", rec_text(line, &tags));
    maybe("id", snap.found_id(task));
    facts.extend(claim_fact(call, task, tags.owner));
    facts.extend(relation_facts(snap, task, numbers));
    facts.extend(link_facts(call.home, task, snap));
    facts.extend(tag_facts(snap, task));
    facts
}

fn claim_fact(
    call: &Call<'_>,
    task: &Task,
    owner: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let text = task.claim_text(owner)?;
    let clock = call.ops.clock;
    let since = match task.state() {
        State::Doing => task
            .started_text(clock, true)
            .map(|t| format!(" since {t}")),
        State::Done => task.ended_text(clock).map(|end| {
            let began = task
                .started_text(clock, false)
                .map_or_default(|t| format!(", started {t}"));
            format!("{began}, ended {end}")
        }),
        State::Todo => None,
    };
    let since = since.unwrap_or_default().into_bytes();
    Some(fact(&[&text, &since]))
}

fn relation_facts(
    snap: &Snapshot,
    task: &Task,
    numbers: Option<&Numbers>,
) -> Vec<Vec<u8>> {
    let mut facts = Vec::new();
    let blockers: Vec<Vec<u8>> = snap
        .blockers_of(task)
        .map(|b| blocker_text(snap, b, numbers))
        .collect();
    if !blockers.is_empty() {
        facts.push(labelled("blocked by", &blockers.join(&b", "[..])));
    }
    let dangling: Vec<&[u8]> = snap.dangling(task).collect();
    if !dangling.is_empty() {
        let list = dangling.join(&b", "[..]);
        facts.push(labelled(Notice::NoPrerequisite.words(), &list));
    }
    if task.cycle() {
        let text = cycle_text(snap, task, numbers);
        facts.push(labelled(Notice::Cycle.words(), text.as_bytes()));
    }
    facts
}

/// The number of a task: its file line when no list is shown.
fn number(numbers: Option<&Numbers>, snap: &Snapshot, task: &Task) -> String {
    numbers.map_or_else(|| task.handle(), |n| n.of(snap, task))
}

fn blocker_text(
    snap: &Snapshot,
    blocker: &Task,
    numbers: Option<&Numbers>,
) -> Vec<u8> {
    let mut text = number(numbers, snap, blocker).into_bytes();
    text.push(b' ');
    text.extend_from_slice(&snap.line(blocker).text());
    if let Some(id) = snap.found_id(blocker) {
        text.extend_from_slice(b" (id:");
        text.extend_from_slice(id);
        text.push(b')');
    }
    text
}

fn cycle_text(
    snap: &Snapshot,
    task: &Task,
    numbers: Option<&Numbers>,
) -> String {
    let path: Vec<TaskId> =
        snap.cycle_path(task.task_id()).unwrap_or_default();
    let mut parts: Vec<String> = path
        .iter()
        .filter_map(|&m| snap.task(m))
        .map(|t| number(numbers, snap, t))
        .collect();
    parts.push(number(numbers, snap, task));
    parts.join(" → ")
}

fn link_facts(
    home: Option<&Path>,
    task: &Task,
    snap: &Snapshot,
) -> Vec<Vec<u8>> {
    links(snap, task, home)
        .into_iter()
        .map(|link| match link {
            Link::File(LinkedFile { path, .. }) => {
                let state = if path.exists() { "exists" } else { "missing" };
                let path = path.as_os_str().as_bytes();
                fact(&[b"file: ", path, b" (", state.as_bytes(), b")"])
            }
            Link::Url(url) => fact(&[b"url: ", &url]),
        })
        .collect()
}

fn tag_facts(snap: &Snapshot, task: &Task) -> Vec<Vec<u8>> {
    let line = snap.line(task);
    let done = task.state() == State::Done;
    let repeats = line.repeats();
    let mut facts: Vec<Vec<u8>> = line
        .of_kind(Kind::Tag)
        .filter(|t| !is_structural(t.key, done))
        .filter(|t| !t.ignored(&repeats))
        .map(|t| fact(&[b"tag: ", t.text]))
        .collect();
    for extra in &repeats {
        facts.push(fact(&[
            b"extra: ",
            extra.text,
            b" (ignored, the first ",
            extra.key,
            b": counts)",
        ]));
    }
    facts
}

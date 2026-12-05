//! `lsty help --agent`: a compact guide for LLM agents. The retries and
//! the exit codes are generated; the other parts are fixed text.

use crate::{
    help::{GUIDE_WIDTH, exit_lines, retry_text, wrap},
    matrix::Row,
};

/// The fixed parts of the guide, in order; the retries follow them.
const INTRO: [&[&str]; 9] = [
    &[
        "# Identity",
        "Set LSTY_OWNER once per run: agent-<first 4 session-id characters>. Use it for",
        "every call; never a bare model or product name. Never --human or --no-config.",
        "A restart is a new run. Project config layers over home unless -d/LSTY_CONFIG.",
    ],
    &[
        "# Calls",
        "Change the todo and done files only through lsty. Use --json and only id:",
        "references; `lsty id NR --expect TEXT` assigns an id. Commands are",
        "all-or-nothing; no-ops exit 0. today is lsty's date. version changes only on",
        "field removal, renaming, or a change of type or meaning. On no_file, never",
        "retry with --create: report file and found_by (the step that chose the file)",
        "to the human. todo.sh's shorthelp, command ACTION, listaddons and report work.",
    ],
    &[
        "# Getting work",
        "`next --start` claims the next ready task; a retry resumes the same claim.",
        "Read its files before working. next may also return:",
        "- your blocked claim: work on its blocker or stop it; a dep stops a claim.",
        "- a resumed claim you cannot have made this run: a name collision. Leave it",
        "  untouched, choose a new LSTY_OWNER and tell the human.",
        "- no task, with blocked_count, later_count or claimed_count above 0: the",
        "  queue is not done; tasks wait on a prerequisite, a start date or a worker.",
        "`wait IDS…` returns when one of the tasks changes, or at once if one is done",
        "(exit 5 after --timeout, default 1h; 0: no limit). It watches only those ids:",
        "to add one, end it and wait on all. Check them with `lsty show` before acting.",
    ],
    &[
        "# Files",
        "files[] holds links. kind file: raw (as written), path (full path), exists.",
        "kind url: only url (whole address). Relative file: links start at the",
        "todo file's folder (file:../notes/plan.md); ~ is home.",
    ],
    &[
        "# Queries",
        "ls terms and --filter accept words, +project, @context, key:value and is:STATE",
        "(see `lsty help`). All terms must match; a|b matches either; -TERM excludes what",
        "TERM matches. not, or and and are literal words, not operators: write '+a -@b'",
        "or '+a @b|@c'; +\"a|b\" spells a name the plain form cannot.",
    ],
    &[
        "# Adding",
        "Retryable add: `add --if-absent TEXT`. lsty gives agents their ids; read one",
        "back with --print-id or --json (--print-id prints only the id; next --start",
        "takes it too). `add --blocks REF TEXT` adds a task with an id and makes REF wait",
        "for it, in one write. In any text, put a +word, @word or key:value that is not a",
        "project, context or tag in backticks (`@home`): text between them is literal.",
    ],
    &[
        "# Dates",
        "Dates may be relative (+3d, fri), counted from today. To retry a command,",
        "reuse the ISO date its result gave, or `lsty show` the task if that was lost.",
    ],
    &[
        "# Claims",
        "                              nobody        yours         other's",
        "  start                       claims        no-op         claimed",
        "  do                          wrong_state   done          claimed",
        "  stop, wontdo, del, replace  allowed       allowed       claimed",
        "  other changes               allowed       allowed       warning",
        "Use --takeover and wontdo only when told to.",
    ],
    &[
        "# Retries",
        "commands: reference; retry (repeats: done again; detected: refused, exit 3)",
    ],
];

/// The guide, one string per line.
pub(crate) fn agent_guide(rows: &[Row]) -> Vec<String> {
    let mut lines: Vec<String> = INTRO
        .iter()
        .flat_map(|part| part.iter().map(|l| (*l).to_owned()))
        .collect();
    lines.extend(retry_lines(rows));
    lines.push("# Exit codes".to_owned());
    lines.extend(
        exit_lines()
            .iter()
            .flat_map(|line| wrap("", "     ", line.trim(), GUIDE_WIDTH)),
    );
    lines
}

/// One line for the commands that share a reference and a retry.
fn retry_lines(rows: &[Row]) -> Vec<String> {
    let mut groups: Vec<(String, String)> = Vec::new();
    for row in rows {
        let rule = format!("{}; {}", row.agent_ref, retry_text(&row.retry));
        match groups.iter_mut().find(|group| group.1 == rule) {
            Some(group) => group.0 = format!("{}, {}", group.0, row.command),
            None => groups.push((row.command.to_owned(), rule)),
        }
    }
    groups
        .iter()
        .flat_map(|(commands, rule)| {
            wrap("  ", "      ", &format!("{commands}: {rule}"), GUIDE_WIDTH)
        })
        .collect()
}

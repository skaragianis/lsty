//! Rows: the tasks the list shows, with what its columns need.

use std::{cell::RefCell, rc::Rc};

use jiff::Timestamp;
use lsty_core::{
    config::{Config, Hidden},
    errs::{Nr, Source, lossy},
    list::{Claim, Snapshot, SortField, State, Task, TaskId},
    query::Category,
    theme::{Parts, Slot, state_slot},
    todotxt::{Kind, Line, TokenView, inside_span, is_claim_key},
};

use crate::{
    reldate::{Cell, Today, claim_cell, date_cell},
    sticky::{Sticky, WORD},
    text::{Span, width_of},
    track::{Place, place_of},
    view::Scope,
};

const MARKER_DONE: &str = "✓";
const MARKER_WONTDO: &str = "✗";
const MARKER_BLOCKED: &str = "⧗";
/// The marker of a task with a valid `rec:`, where none else shows.
const MARKER_RECURRING: &str = "↻";
/// The marker of a task an agent claimed, and the sign of the doing filter.
pub(crate) const MARKER_DOING: &str = "▶";
/// The marker of a task the human claimed.
const MARKER_HUMAN_DOING: &str = "▷";

/// How a text falls on screen lines: the widths of the first and later
/// lines, and the most lines; the last ends with an ellipsis when the text
/// goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) first: usize,
    pub(crate) later: usize,
    pub(crate) lines: usize,
}

impl Shape {
    /// The width of row `r`.
    pub(crate) const fn row(self, r: usize) -> usize {
        if r == 0 { self.first } else { self.later }
    }

    /// The cells the rows hold with a break space between each two.
    pub(crate) const fn room(self) -> usize {
        self.first
            .saturating_add((self.lines - 1).saturating_mul(self.later + 1))
    }
}

/// The rows a text took for a shape.
#[derive(Clone, Debug)]
pub(crate) struct Wrapped {
    pub(crate) shape: Shape,
    pub(crate) rows: Rc<Vec<Vec<Span<'static>>>>,
}

/// One task of the list.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) id: TaskId,
    pub(crate) nr: Nr,
    pub(crate) source: Source,
    /// The slot that styles the whole row, when there is one.
    pub(crate) base: Option<Slot>,
    /// The task is done: the attributes of `done` go over every part.
    pub(crate) done: bool,
    /// What the colour of the task's words depends on.
    pub(crate) parts: Parts,
    pub(crate) marker: Span<'static>,
    /// The priority column of the row, if it has one.
    pub(crate) priority: Option<Span<'static>>,
    pub(crate) date: Cell,
    /// The `id:` of the task, bare; empty without one, or with `show_ids` off.
    pub(crate) id_cell: Cell,
    /// The state and duration of the claim.
    pub(crate) duration: Cell,
    /// The width of the task text, in cells.
    pub(crate) text_width: usize,
    /// The view does not match the task; it is held in sight for now.
    pub(crate) sticky: bool,
    /// The rows the text takes, once worked out.
    pub(crate) lines: RefCell<Option<Wrapped>>,
    /// The rows the text needs up to the rows of a shape, once worked out.
    pub(crate) need: std::cell::Cell<Option<(Shape, usize)>>,
}

/// What a row takes from the clock and the config.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context {
    pub(crate) today: Today,
    pub(crate) now: Timestamp,
    pub(crate) inline: Inline,
}

/// Which tags a row shows in its text.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inline {
    ids: bool,
}

impl Inline {
    pub(crate) const fn new(config: &Config) -> Self {
        Self {
            ids: config.show_ids,
        }
    }

    /// Whether `tok` is a part of the task text: every token but the tags
    /// that the text leaves out.
    pub(crate) fn in_text(self, tok: &TokenView<'_>) -> bool {
        tok.kind != Kind::Tag
            || !(matches!(tok.key, b"pri" | b"due")
                || is_claim_key(tok.key)
                || tok.key == b"id"
                || (!self.ids && tok.key == b"dep"))
    }
}

/// Which kinds of tasks the list shows.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one switch for each kind of task that can be hidden"
)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shows {
    later: bool,
    blocked: bool,
    done: bool,
    archive: bool,
}

impl Shows {
    pub(crate) fn new(config: &Config) -> Self {
        let on = |what| !config.hidden_tasks.contains(&what);
        Self {
            later: on(Hidden::Later),
            blocked: on(Hidden::Blocked),
            done: on(Hidden::Done),
            archive: on(Hidden::Archive),
        }
    }

    /// Whether the switch of `what` is on.
    pub(crate) const fn on(self, what: Hidden) -> bool {
        match what {
            Hidden::Later => self.later,
            Hidden::Blocked => self.blocked,
            Hidden::Done => self.done,
            Hidden::Archive => self.archive,
        }
    }

    /// Whether the archive switch, or a filter that asks for archived
    /// tasks (`archived`), lets `task` into the list.
    pub(crate) fn lists(self, task: &Task, archived: bool) -> bool {
        self.archive || archived || task.source() != Source::Done
    }

    /// Whether the switches let `task` into the view.
    pub(crate) fn holds(self, task: &Task, asked: &[Category]) -> bool {
        self.hiding(task, asked).is_none()
    }

    /// The switch that keeps `task` out of the view, if one does. A
    /// category in `asked` is shown whatever its switch says, and a doing
    /// task whatever the Later and Blocked switches say.
    pub(crate) fn hiding(
        self,
        task: &Task,
        asked: &[Category],
    ) -> Option<Hidden> {
        let off = |flag: bool, cat: Category, member: bool| {
            member && !flag && !asked.contains(&cat)
        };
        let doing = task.state() == State::Doing;
        // Each switch is asked only when the one before lets the task in.
        if !self.lists(task, asked.contains(&Category::Archived)) {
            Some(Hidden::Archive)
        } else if off(self.done, Category::Done, done_in_todo(task)) {
            Some(Hidden::Done)
        } else if off(self.later, Category::Later, !doing && task.later()) {
            Some(Hidden::Later)
        } else {
            off(self.blocked, Category::Blocked, !doing && task.blocked())
                .then_some(Hidden::Blocked)
        }
    }

    /// Switches `what` the other way.
    pub(crate) const fn flip(&mut self, what: Hidden) {
        let flag = match what {
            Hidden::Later => &mut self.later,
            Hidden::Blocked => &mut self.blocked,
            Hidden::Done => &mut self.done,
            Hidden::Archive => &mut self.archive,
        };
        *flag = !*flag;
    }
}

/// Whether `task` is a done task of the todo file: the done switch is for
/// it, and the archive has its own.
fn done_in_todo(task: &Task) -> bool {
    task.state() == State::Done && task.source() != Source::Done
}

/// The rows of the tasks that `scope` lets in, and of the sticky ones,
/// in the order of `sort`.
pub(crate) fn build(
    snap: &Snapshot,
    scope: &Scope<'_>,
    ctx: Context,
    sort: SortField,
    sticky: &Sticky,
) -> Vec<Row> {
    // The done file is not walked while none of its tasks can be listed.
    let from = if scope.lists_archived() || !sticky.is_empty() {
        snap.tasks()
    } else {
        snap.in_source(Source::Todo)
    };
    let mut tasks: Vec<&Task> = from.iter().collect();
    if sort == SortField::File {
        tasks = sticky.placed(tasks);
    } else {
        snap.sort(&mut tasks, sort);
    }
    let listed: Vec<_> = tasks
        .into_iter()
        .filter_map(|task| {
            if scope.holds(snap, task) {
                Some((task, false))
            } else {
                sticky.has(place_of(task)).then_some((task, true))
            }
        })
        .collect();
    listed
        .into_iter()
        .map(|(task, stuck)| {
            if stuck {
                Row::stuck(snap, task, ctx)
            } else {
                Row::new(snap, task, ctx)
            }
        })
        .collect()
}

impl Row {
    /// Where the row's line stands in its file.
    pub(crate) fn place(&self) -> Place {
        Place {
            source: self.source,
            nr: self.nr,
        }
    }

    fn new(snap: &Snapshot, task: &Task, ctx: Context) -> Self {
        let line = snap.line(task);
        let base = base_slot(task);
        let mut date = date_cell(task, line, ctx.today);
        if whole(base).is_some() && !date.text.is_empty() {
            date.slot = base;
        }
        let duration = claim_cell(task, ctx.now);
        let id_cell = snap
            .id_text(task)
            .filter(|_| ctx.inline.ids)
            .map_or_default(|id| Cell {
                text: lossy(id),
                slot: whole(base).or(Some(Slot::Id)),
            });
        Self {
            id: task.task_id(),
            nr: task.nr(),
            source: task.source(),
            base,
            done: state_slot(task) == Slot::Done,
            parts: Parts::of(task, Some(ctx.today)),
            marker: marker(snap, task, base),
            priority: priority_span(task, line, base),
            date,
            id_cell,
            duration,
            text_width: tokens_width(line, ctx.inline),
            sticky: false,
            lines: RefCell::default(),
            need: std::cell::Cell::default(),
        }
    }

    /// The row of a task that the view does not match: muted, with the
    /// word in place of the date and claim.
    fn stuck(snap: &Snapshot, task: &Task, ctx: Context) -> Self {
        let base = Some(Slot::Muted);
        let row = Self::new(snap, task, ctx);
        Self {
            base,
            done: false,
            marker: marker(snap, task, base),
            priority: priority_span(task, snap.line(task), base),
            date: Cell {
                text: WORD.to_owned(),
                slot: base,
            },
            id_cell: Cell {
                slot: base,
                ..row.id_cell
            },
            duration: Cell::default(),
            sticky: true,
            ..row
        }
    }
}

pub(crate) fn base_slot(task: &Task) -> Option<Slot> {
    Some(state_slot(task))
        .filter(|slot| [Slot::Muted, Slot::Blocked].contains(slot))
}

pub(crate) fn marker(
    snap: &Snapshot,
    task: &Task,
    base: Option<Slot>,
) -> Span<'static> {
    let plain = whole(base).or(Some(Slot::Text));
    if snap.is_wontdo(task) {
        Span::new(MARKER_WONTDO, plain)
    } else if task.state() == State::Done {
        Span::new(MARKER_DONE, plain)
    } else if task.blocked() {
        Span::new(MARKER_BLOCKED, Some(Slot::Blocked))
    } else if task.state() == State::Doing {
        let human = task.claim() == Claim::Human;
        let marker = if human {
            MARKER_HUMAN_DOING
        } else {
            MARKER_DOING
        };
        Span::new(marker, Some(Slot::Doing))
    } else if snap.line(task).tags().rec.is_some() {
        Span::new(MARKER_RECURRING, plain)
    } else {
        Span::new(" ", None)
    }
}

/// The priority column: `(A)`, or nothing for no priority and for a
/// done task.
fn priority_span(
    task: &Task,
    line: &Line,
    base: Option<Slot>,
) -> Option<Span<'static>> {
    let pri = line.priority().filter(|_| task.state() != State::Done)?;
    let slot = whole(base).unwrap_or_else(|| Slot::of_priority(pri));
    let text = format!("({pri})");
    Some(Span::new(text, Some(slot)))
}

/// The slot that styles the whole row: a blocked row only styles its
/// plain words, and a done row none.
pub(crate) fn whole(base: Option<Slot>) -> Option<Slot> {
    base.filter(|&slot| slot != Slot::Blocked)
}

/// The slot of a word of a row: the rule's, unless the row is muted
/// whole; the plain words of a blocked row are `blocked`.
pub(crate) fn token_slot(
    tok: &TokenView<'_>,
    base: Option<Slot>,
    parts: Parts,
) -> Slot {
    match (base, parts.slot(tok)) {
        (Some(Slot::Blocked), Slot::Text) => Slot::Blocked,
        (Some(Slot::Blocked) | None, slot) => slot,
        (Some(whole), _) => whole,
    }
}

/// The description without the tokens other columns show or that are
/// hidden, one space between tokens.
pub(crate) fn text_spans(
    line: &Line,
    (base, parts): (Option<Slot>, Parts),
    inline: Inline,
) -> Vec<Span<'_>> {
    let mut out = Vec::new();
    let plain = base.or(Some(Slot::Text));
    for tok in line.tokens().filter(|t| inline.in_text(t)) {
        let slot = Some(token_slot(&tok, base, parts));
        if !out.is_empty() {
            // only a blank inside a backtick span takes its style
            let within = tok.quoted && inside_span(line.raw(), tok.start);
            out.push(Span::new(" ", if within { slot } else { plain }));
        }
        out.push(Span::new(lossy(tok.text), slot));
    }
    out
}

/// The width of the text of a line, one space between tokens, without
/// building any spans.
fn tokens_width(line: &Line, inline: Inline) -> usize {
    let mut total = 0;
    let mut count = 0_usize;
    for tok in line.tokens().filter(|tok| inline.in_text(tok)) {
        total += width_of(&lossy(tok.text));
        count += 1;
    }
    total + count.saturating_sub(1)
}

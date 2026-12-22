//! The tasks list when a task may take more than one screen line: how many
//! screen lines each task takes, what the later lines show, and which tasks
//! are in view.

use std::rc::Rc;

use lsty_core::{
    theme::{Parts, Slot},
    todotxt::{Kind, Line},
};

use crate::{
    columns::Layout,
    model::Model,
    rows::{Inline, Row, Shape, Wrapped, text_spans},
    sizes::Sizes,
    text::{ELLIPSIS, Span, cut, fit},
    wrap::wrap_words,
};

/// How far in the rows after the first start, from the text's left edge,
/// when there is no number column.
pub(crate) const INDENT: usize = 2;

/// How the tasks of the list fall on screen lines.
pub(crate) struct Tall<'a> {
    model: &'a Model,
    /// The cells before the text on the later lines.
    pub(crate) lead: usize,
    /// The width of the text on the first line and on the later lines, and
    /// the most lines a task takes.
    shape: Shape,
}

/// What an entry of the list pane is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The task at this row of the list.
    Row(usize),
    /// The field of INSERT mode.
    Field,
}

/// Where the field stands among the rows, and how many it takes.
#[derive(Clone, Copy)]
struct Spot {
    at: usize,
    height: usize,
    replacing: bool,
}

/// The entries of the list pane: the rows, one after the other, with
/// the field of INSERT mode in place of one or before one.
pub(crate) struct Stack<'a> {
    pub(crate) tall: Option<Tall<'a>>,
    field: Option<Spot>,
}

impl Stack<'_> {
    /// What entry `v` is.
    pub(crate) fn entry(&self, v: usize) -> Entry {
        match self.field.map(|f| (v.checked_sub(f.at), f.replacing)) {
            Some((Some(0), _)) => Entry::Field,
            Some((Some(_), false)) => Entry::Row(v - 1),
            Some(_) | None => Entry::Row(v),
        }
    }

    /// The rows entry `v` takes.
    pub(crate) fn height(&self, v: usize) -> usize {
        match (self.entry(v), self.field, &self.tall) {
            (Entry::Field, Some(f), _) => f.height,
            (Entry::Row(i), _, Some(tall)) => tall.height(i),
            _ => 1,
        }
    }
}

impl Model {
    /// How the tasks fall on screen lines, when one may take more than one.
    fn tall(&self) -> Option<Tall<'_>> {
        (self.list_lines() > 1 && !self.rows.is_empty()).then(|| self.spread())
    }

    /// How the tasks would fall on screen lines.
    pub(crate) fn spread(&self) -> Tall<'_> {
        let w = usize::from(self.panes(self.dims()).list.width);
        let layout: Layout = self.list_layout(w);
        let lead = layout.lead();
        // the number column already shows where a task starts
        let indent = if layout.gutter > 0 { 0 } else { INDENT };
        Tall {
            model: self,
            lead: 1 + lead + indent,
            shape: Shape {
                first: layout.text,
                later: layout.text.saturating_sub(indent),
                lines: self.list_lines(),
            },
        }
    }

    /// Runs `f` on the list pane: its entries and the arithmetic of
    /// its view, every entry as tall as it is drawn.
    pub(crate) fn stacked<R>(
        &self,
        f: impl FnOnce(&Stack<'_>, Sizes<'_>) -> R,
    ) -> R {
        let field = self.edit.as_ref().map(|draft| Spot {
            at: self.field_at(),
            height: self.field_height(),
            replacing: draft.replacing(),
        });
        let stack = Stack {
            tall: self.tall(),
            field,
        };
        let len =
            self.rows.len() + usize::from(field.is_some_and(|f| !f.replacing));
        let height = |v: usize| stack.height(v);
        let plain = stack.tall.is_none() && field.is_none();
        let (top, rows) = self.cut;
        let size = Sizes {
            len,
            rows: self.pane_rows(),
            heights: (!plain).then_some(&height),
            cut: (
                top,
                if field.is_none() {
                    rows.min(height(top) - 1)
                } else {
                    0
                },
            ),
        };
        f(&stack, size)
    }

    /// Runs `f` on the arithmetic of the view of the list pane.
    pub(crate) fn sized<R>(&self, f: impl FnOnce(Sizes<'_>) -> R) -> R {
        self.stacked(|_, size| f(size))
    }

    /// The task at line `line` of the list pane, if there is one.
    pub(crate) fn task_at_line(&self, line: usize) -> Option<usize> {
        self.stacked(|stack, size| {
            let mut start = 0;
            let found = size.shown(self.top).into_iter().find(|&(_, n)| {
                start += n;
                line < start
            });
            match found.map(|(v, _)| stack.entry(v)) {
                Some(Entry::Row(i)) => Some(i),
                Some(Entry::Field) | None => None,
            }
        })
    }
}

impl Tall<'_> {
    /// The screen lines task `i` takes, 1 when there is no such task.
    pub(crate) fn height(&self, i: usize) -> usize {
        let Some(row) = self.model.rows.get(i) else {
            return 1;
        };
        if row.text_width <= self.shape.first {
            return 1;
        }
        self.lines(i).len()
    }

    /// The text of task `i` on its rows, the last cut with an ellipsis.
    /// Worked out once for the widths, as every move and draw asks again.
    pub(crate) fn lines(&self, i: usize) -> Rc<Vec<Vec<Span<'static>>>> {
        let Some(row) = self.model.rows.get(i) else {
            return Rc::default();
        };
        let mut kept = row.lines.borrow_mut();
        match &*kept {
            Some(w) if w.shape == self.shape => Rc::clone(&w.rows),
            Some(_) | None => {
                let lines = Rc::new(self.wrap(i, self.shape));
                *kept = Some(Wrapped {
                    shape: self.shape,
                    rows: Rc::clone(&lines),
                });
                lines
            }
        }
    }

    /// Row `n` of task `i` after the first, from the left edge of the list.
    pub(crate) fn later(&self, i: usize, n: usize) -> Vec<Span<'static>> {
        let mut spans = vec![Span::blanks(self.lead, None)];
        spans.extend(self.lines(i).get(n).into_iter().flatten().cloned());
        spans
    }

    /// The screen lines the longest task needs for its whole text, counted up
    /// to the lines of the pane.
    pub(crate) fn most(&self) -> usize {
        // none are counted after a task that reaches them
        let cap = Shape {
            lines: self.model.pane_rows().max(1),
            ..self.shape
        };
        let mut most = 1;
        for (i, row) in self.model.rows.iter().enumerate() {
            most = most.max(self.need(i, row, cap));
            if most == cap.lines {
                break;
            }
        }
        most
    }

    /// The rows task `i`, shown as `row`, needs for its whole text, up to
    /// the rows of `cap`; worked out once for a shape.
    fn need(&self, i: usize, row: &Row, cap: Shape) -> usize {
        if row.text_width <= self.shape.first {
            return 1;
        }
        match row.need.get() {
            Some((was, rows)) if was == cap => rows,
            Some(_) | None => {
                let rows = self.wrap(i, cap).len();
                row.need.set(Some((cap, rows)));
                rows
            }
        }
    }

    /// The text of task `i` on the rows of `shape`, the last cut with an
    /// ellipsis.
    fn wrap(&self, i: usize, shape: Shape) -> Vec<Vec<Span<'static>>> {
        let m = self.model;
        let Some(row) = m.rows.get(i) else {
            return vec![Vec::new()];
        };
        let Some(task) = m.snap.task(row.id) else {
            return vec![Vec::new()];
        };
        let inline = Inline::new(&m.deps.config);
        let mut lines =
            lay_out(m.snap.line(task), (row.base, row.parts), inline, shape);
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        lines
    }
}

/// The text of `line` on the rows of `shape`, the last cut with an
/// ellipsis. When that cut would leave a project or context out or cut it,
/// they follow the ellipsis instead.
pub(crate) fn lay_out(
    line: &Line,
    paint: (Option<Slot>, Parts),
    inline: Inline,
    shape: Shape,
) -> Vec<Vec<Span<'static>>> {
    let spans = text_spans(line, paint, inline);
    let base = paint.0;
    let Shape { lines: most, .. } = shape;
    let row = move |r| shape.row(r);
    // the spans that start by the cell after the cells the rows hold lay out
    // the rows as the whole text
    let room = shape.room();
    let mut at = 0;
    let held = spans.iter().take_while(|s| {
        at += s.cells();
        at - s.cells() <= room.saturating_add(1)
    });
    let text = &spans[..held.count()];
    let lines = wrap_words(text, row);
    if lines.len() <= most {
        // a grapheme wider than its row is the only way a row is too wide
        let fit_row = |(r, line)| fit(line, row(r));
        return lines.into_iter().enumerate().map(fit_row).collect();
    }
    let space = Span::new(" ", base.or(Some(Slot::Text)));
    // token `j` is span `2 * j`, a space between each two
    let kinds: Vec<Kind> = line
        .tokens()
        .filter(|t| inline.in_text(t))
        .map(|t| t.kind)
        .collect();
    // all are shown whole when the last ends before the last two cells
    // of the last row, one for a space and one for the ellipsis
    let edge = |r| {
        if r + 1 < most {
            row(r)
        } else {
            row(r).saturating_sub(2)
        }
    };
    let last = (0..spans.len()).rev().find(|&n| is_tag(&kinds, n));
    let whole = |n| wrap_words(&spans[..=n], edge).len() <= most;
    if last.is_none_or(|n| n < text.len() && whole(n)) {
        return clip(lines, most, row(most - 1), &space);
    }
    with_tags(&spans, &kinds, shape, &space)
}

/// Whether span `n` is a project or a context.
fn is_tag(kinds: &[Kind], n: usize) -> bool {
    n.is_multiple_of(2)
        && matches!(kinds.get(n / 2), Some(Kind::Project | Kind::Context))
}

/// The text cut with an ellipsis as late as lets every project and
/// context it does not hold whole follow it in `rows` rows, contexts
/// first, each once in the order written and none the text holds a copy
/// of whole; the last cut when they do not fit.
fn with_tags(
    spans: &[Span<'_>],
    kinds: &[Kind],
    shape: Shape,
    space: &Span<'static>,
) -> Vec<Vec<Span<'static>>> {
    let Shape { lines: most, .. } = shape;
    let row = move |r| shape.row(r);
    let room = shape.room();
    let ends: Vec<usize> = spans
        .iter()
        .scan(0, |at, s| {
            *at += s.cells();
            Some(*at)
        })
        .collect();
    let ends = &ends[..];
    let mut tags: Vec<usize> = (0..spans.len())
        .filter(|&n| is_tag(kinds, n))
        .filter(|&n| {
            !(0..n).any(|m| is_tag(kinds, m) && spans[m].text == spans[n].text)
        })
        .collect();
    tags.sort_by_key(|&n| kinds[n / 2] == Kind::Project);
    let tags = &tags[..];
    // the projects and contexts the text up to cell `c` does not hold
    let moved = |c: usize| tags.iter().copied().filter(move |&n| ends[n] > c);
    let build = |c: usize| {
        let held = ends.partition_point(|&e| e < c) + 1;
        let mut out = cut(spans[..held.min(spans.len())].to_vec(), c);
        let slot = out.last().or_else(|| spans.first()).and_then(|s| s.slot);
        out.push(Span::new(ELLIPSIS, slot));
        for n in moved(c) {
            out.extend([space.clone(), spans[n].clone()]);
        }
        out
    };
    // cut inside or after a word, never after a space nor inside or
    // after a project or context; what is needed only shrinks as the cut
    // moves left
    let need =
        |c| c + 1 + moved(c).map(|n| 1 + spans[n].cells()).sum::<usize>();
    (0..spans.len())
        .rev()
        .filter(|&n| spans[n].text != " " && !is_tag(kinds, n))
        .flat_map(|n| {
            let end = ends[n];
            (end - spans[n].cells() + 1..=end).rev()
        })
        .skip_while(|&c| need(c) > room)
        .map(|c| wrap_words(&build(c), row))
        .find(|lines| lines.len() <= most)
        .unwrap_or_else(|| {
            clip(wrap_words(&build(0), row), most, row(most - 1), space)
        })
}

/// `lines` cut to `rows`, the rows past the last joined onto it and cut
/// to `width` cells with an ellipsis, `space` between them.
fn clip(
    mut lines: Vec<Vec<Span<'static>>>,
    rows: usize,
    width: usize,
    space: &Span<'static>,
) -> Vec<Vec<Span<'static>>> {
    let rest = lines.split_off(lines.len().min(rows - 1));
    if !rest.is_empty() {
        let last = rest.join(space);
        lines.push(fit(last, width));
    }
    lines
}

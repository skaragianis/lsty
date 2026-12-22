use super::{
    line::{Holds, Line, Priority, Stamp, TokenView},
    parse::{Head, quoting_words},
};

/// The fields [`build`] writes a line from.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Parts<'a> {
    /// Write the completion mark.
    pub done: bool,
    /// Written on a done line too, after the mark.
    pub priority: Option<Priority>,
    pub completed: Option<Stamp>,
    pub created: Option<Stamp>,
    /// Written as it is, after one space that follows the parts above.
    pub description: &'a [u8],
}

impl Parts<'_> {
    /// What the description holds, read as a line reads its own.
    pub(crate) fn holds(&self) -> Holds {
        let desc = self.description;
        Holds::of(
            quoting_words(desc, 0).map(|t| {
                (t.kind, desc.get(t.start..t.end).unwrap_or_default())
            }),
        )
    }
}

#[cfg(test)]
thread_local! {
    /// How many lines were built from parts, so that a test can hold a
    /// write to one per task.
    pub(crate) static BUILT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// How many lines a cut took a token out of, so that a test can hold
    /// a write to one cut per line.
    pub(crate) static CUT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// How many words `quoting_words` lexed and how many dep values
    /// `Tags::add` compared, so that a test can hold a write to words
    /// that do not grow with each question.
    pub(crate) static WORDS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Writes the line for `parts` in grammar order, `x`, priority,
/// completion date, creation date, description, with one space after each
/// part that is set.
pub(crate) fn build(parts: &Parts<'_>) -> Vec<u8> {
    #[cfg(test)]
    BUILT.with(|n| n.set(n.get() + 1));
    let head = b"x (A) 2026-01-01 2026-01-01 ".len();
    let mut out = Vec::with_capacity(head + parts.description.len());
    if parts.done {
        out.extend_from_slice(b"x ");
    }
    if let Some(p) = parts.priority {
        out.extend_from_slice(&[b'(', p.letter(), b')', b' ']);
    }
    for date in [parts.completed, parts.created].into_iter().flatten() {
        out.extend_from_slice(date.as_str().as_bytes());
        out.push(b' ');
    }
    out.extend_from_slice(parts.description);
    out
}

/// The line for `parts` with `edit` made to it, which cuts and appends
/// tokens. When the text then starts like a stamp or is only spaces, so
/// that the line would not read back as `parts` with that text, it gets a
/// creation date in front, see [`with_created`]: the text is then text, and
/// kept. On a done line with no completion date the edit is made in front
/// of the text instead: a token it adds goes first, one it cuts stays.
pub(crate) fn anchored(
    parts: &Parts<'_>,
    anchor: Stamp,
    edit: impl Fn(&Line) -> Line,
) -> Line {
    // A text that starts like a stamp already is not edited without a date.
    if Head::of(parts.description).desc_start > 0
        && let Some(dated) = with_created(parts, anchor)
    {
        return as_text(parts, &dated, edit);
    }
    settled(parts, &Line::parse(build(parts)), anchor, edit)
}

/// [`anchored`] for the parts of `line`, which it is already.
pub(crate) fn anchored_line(
    line: &Line,
    anchor: Stamp,
    edit: impl Fn(&Line) -> Line,
) -> Line {
    settled(&line.parts(), line, anchor, edit)
}

/// `line` without the tokens that `matches` accepts, as [`anchored_line`]
/// settles it, but cut once; `None` on a done line with no completion date
/// whose text the cut would make a stamp: that line keeps them.
pub(crate) fn anchored_cut(
    line: &Line,
    anchor: Stamp,
    matches: impl Fn(&TokenView<'_>) -> bool,
) -> Option<Line> {
    let (parts, edited) = (line.parts(), line.cut(matches));
    let head = line.head().len();
    if has_head(&edited, head) {
        return Some(edited);
    }
    // The cut leaves what is in front of the text, which ends the line.
    let description = edited.raw().get(head..).unwrap_or_default();
    let parts = Parts {
        description,
        ..parts
    };
    Some(Line::parse(build(&with_created(&parts, anchor)?)))
}

/// [`anchored`], given the `line` that `parts` build.
fn settled(
    parts: &Parts<'_>,
    line: &Line,
    anchor: Stamp,
    edit: impl Fn(&Line) -> Line,
) -> Line {
    let with = |description| {
        Line::parse(build(&Parts {
            description,
            ..*parts
        }))
    };
    let edited = edit(line);
    let start = line.raw().len() - parts.description.len();
    if has_head(&edited, start) {
        return edited;
    }
    let Some(dated) = with_created(parts, anchor) else {
        let front = edit(&with(b""));
        return with(&[front.description(), b" ", parts.description].concat());
    };
    as_text(parts, &dated, edit)
}

/// The line for `parts` with `edit` made to it on `dated`, the same with a
/// creation date: the text is text there, so that what is appended goes
/// after it and its spaces. The line may do without the date after all.
fn as_text(
    parts: &Parts<'_>,
    dated: &Parts<'_>,
    edit: impl Fn(&Line) -> Line,
) -> Line {
    let held = edit(&Line::parse(build(dated)));
    let description = held.description();
    let bare = build(&Parts {
        description,
        ..*parts
    });
    if Head::of(&bare).desc_start == bare.len() - description.len() {
        Line::parse(bare)
    } else {
        held
    }
}

/// `parts`, which have no creation date, with one: no word of the text can
/// read as a stamp after it. It is the completion date, so that the line is
/// never created after it was done, or else `anchor`. `None` on a done line
/// with no completion date, which has no date of its own.
fn with_created<'a>(parts: &Parts<'a>, anchor: Stamp) -> Option<Parts<'a>> {
    if parts.done && parts.completed.is_none() {
        return None;
    }
    let created = parts.completed.or(Some(anchor));
    Some(Parts { created, ..*parts })
}

/// Whether all of `line` after its first `head` bytes reads as its text.
fn has_head(line: &Line, head: usize) -> bool {
    line.head().len() == head
}

/// Whether `a` and `b` have the same done mark, priority and dates.
pub(super) fn same_head(a: &Parts<'_>, b: &Parts<'_>) -> bool {
    (a.done, a.priority) == (b.done, b.priority)
        && (a.completed, a.created) == (b.completed, b.created)
}

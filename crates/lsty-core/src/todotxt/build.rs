use super::line::{Line, Priority, Stamp};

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

#[cfg(test)]
thread_local! {
    /// How many lines were built from parts, so that a test can hold a
    /// write to one per task.
    pub(crate) static BUILT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Writes the line for `parts` in grammar order, `x`, priority,
/// completion date, creation date, description, with one space after each
/// part that is set.
pub(crate) fn build(parts: &Parts<'_>) -> Vec<u8> {
    #[cfg(test)]
    BUILT.with(|n| n.set(n.get() + 1));
    let mut out = Vec::new();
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
/// tokens. When the text then starts like a stamp, so that the line would
/// read back as other stamps, it gets a creation date in front: a done
/// line's own completion date, so it is never created after it was done,
/// or else `anchor`. The text is then text, and kept. A done line with no
/// completion date has no date of its own: the edit is made in front of
/// its text instead, so a token it adds goes first and a token it cuts
/// stays.
pub(crate) fn anchored(
    parts: &Parts<'_>,
    anchor: Stamp,
    edit: impl Fn(Line) -> Line,
) -> Line {
    dated(parts, Line::parse(build(parts)), anchor, edit)
}

/// [`anchored`] for the parts of `line`, which it is already.
pub(crate) fn anchored_line(
    line: &Line,
    anchor: Stamp,
    edit: impl Fn(Line) -> Line,
) -> Line {
    dated(&line.parts(), line.clone(), anchor, edit)
}

/// `edit` made to `line`, the line `parts` build. Only a line that then
/// reads back with a head `parts` did not give is edited again, with a
/// creation date in front, or in front of its text on a done line with no
/// completion date.
fn dated(
    parts: &Parts<'_>,
    line: Line,
    anchor: Stamp,
    edit: impl Fn(Line) -> Line,
) -> Line {
    let edited = edit(line);
    if same_head(&edited.parts(), parts) {
        return edited;
    }
    if parts.done && parts.completed.is_none() {
        let front = edit(Line::parse(build(&Parts {
            description: b"",
            ..*parts
        })));
        let mut text = front.description().to_vec();
        if !text.is_empty() && !parts.description.is_empty() {
            text.push(b' ');
        }
        text.extend_from_slice(parts.description);
        return Line::parse(build(&Parts {
            description: &text,
            ..*parts
        }));
    }
    // With a creation date no word can read as a stamp: edit the line there.
    let created = parts.created.or(parts.completed).or(Some(anchor));
    edit(Line::parse(build(&Parts { created, ..*parts })))
}

/// Whether `a` and `b` have the same done mark, priority and dates.
fn same_head(a: &Parts<'_>, b: &Parts<'_>) -> bool {
    (a.done, a.priority) == (b.done, b.priority)
        && (a.completed, a.created) == (b.completed, b.created)
}

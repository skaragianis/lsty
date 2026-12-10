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

/// Writes the line for `parts` in grammar order, `x`, priority,
/// completion date, creation date, description, with one space after each
/// part that is set.
pub(crate) fn build(parts: &Parts<'_>) -> Vec<u8> {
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
    if parts.done && parts.completed.is_none() {
        let edited = edit(Line::parse(build(parts)));
        if same_head(&edited.parts(), parts) {
            return edited;
        }
        let front = edit(Line::parse(build(&Parts {
            description: b"",
            ..*parts
        })));
        let mut text = front.description().to_vec();
        if !text.is_empty() {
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
    let held = edit(Line::parse(build(&Parts { created, ..*parts })));
    let description = held.description();
    let bare = Line::parse(build(&Parts {
        description,
        ..*parts
    }));
    if bare.description() == description {
        bare
    } else {
        held
    }
}

/// Whether `a` and `b` have the same done mark, priority and dates.
fn same_head(a: &Parts<'_>, b: &Parts<'_>) -> bool {
    (a.done, a.priority) == (b.done, b.priority)
        && (a.completed, a.created) == (b.completed, b.created)
}

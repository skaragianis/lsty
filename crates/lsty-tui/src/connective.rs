//! The projects and contexts a panel filters by, each with the connective
//! that joins its term to those chosen before it, and the filter text they
//! read as.

use lsty_core::{errs::lossy, query::Query, todotxt::Kind};

/// How a project or context joins the filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Conn {
    /// A term of its own: the task has to match it.
    And,
    /// An alternative in the term of the one before it.
    Or,
    /// A term of its own that the task must not match.
    Not,
}

impl Conn {
    /// What the panel shows beside a project or context: `=` for the
    /// first when it is a plain term.
    const fn mark(self, first: bool) -> &'static str {
        match self {
            Self::And if first => "=",
            Self::And => "&",
            Self::Or => "|",
            Self::Not => "-",
        }
    }
}

/// A project or context that filters, with its connective.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Term {
    pub(crate) name: Vec<u8>,
    pub(crate) conn: Conn,
}

impl Term {
    pub(crate) fn and(name: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.into(),
            conn: Conn::And,
        }
    }
}

/// The state that follows `now` for a project or context that is `first`
/// or not: off, then or (not for the first), and, not, and off again.
pub(crate) fn cycle(first: bool, now: Option<Conn>) -> Option<Conn> {
    match now {
        None if first => Some(Conn::And),
        None => Some(Conn::Or),
        Some(Conn::Or) => Some(Conn::And),
        Some(Conn::And) => Some(Conn::Not),
        Some(Conn::Not) => None,
    }
}

/// Takes `name` out of `active`, handing its connective to the
/// alternative that joined it, so what was excluded stays excluded.
pub(crate) fn drop_name(active: &mut Vec<Term>, name: &[u8]) {
    let Some(i) = active.iter().position(|t| t.name == name) else {
        return;
    };
    let gone = active.remove(i).conn;
    let joined = active.get_mut(i);
    if let Some(after) = joined.filter(|t| t.conn == Conn::Or) {
        after.conn = gone;
    }
}

/// Takes `name` to its next state. One that is added goes last. One
/// that is left out (always from `-`) hands its connective to the
/// alternative that joined it, so what was excluded stays excluded.
pub(crate) fn step(active: &mut Vec<Term>, name: &[u8]) {
    let at = active.iter().position(|t| t.name == name);
    let next = cycle(active.is_empty(), at.map(|i| active[i].conn));
    match (at, next) {
        (Some(i), Some(conn)) => active[i].conn = conn,
        (Some(_), None) => drop_name(active, name),
        (None, conn) => active.extend(conn.map(|conn| Term {
            name: name.to_vec(),
            conn,
        })),
    }
}

/// What the panel shows beside `name`, when it is among `active`.
pub(crate) fn mark(active: &[Term], name: &[u8]) -> Option<&'static str> {
    let at = active.iter().position(|t| t.name == name)?;
    Some(active[at].conn.mark(at == 0))
}

/// The terms of `active` in groups, each with the place of its first
/// one: a term that is not an alternative starts a group, and the
/// alternatives after it join it.
fn groups(active: &[Term]) -> Vec<(usize, &[Term])> {
    let mut out: Vec<(usize, &[Term])> = Vec::new();
    for (i, term) in active.iter().enumerate() {
        match out.last_mut() {
            Some((at, group)) if term.conn == Conn::Or => {
                *group = &active[*at..=i];
            }
            _ => out.push((i, &active[i..=i])),
        }
    }
    out
}

/// The terms of the filter text that the active projects or contexts read
/// as, each with the place of its first: `@a|@b @c -@d`. It is for showing:
/// a project with a `|` in it reads as two.
pub(crate) fn terms(sigil: &str, active: &[Term]) -> Vec<(usize, String)> {
    let text = |group: &[Term]| {
        let names: Vec<String> = group
            .iter()
            .map(|t| format!("{sigil}{}", lossy(&t.name)))
            .collect();
        let minus = if group[0].conn == Conn::Not { "-" } else { "" };
        format!("{minus}{}", names.join("|"))
    };
    groups(active)
        .into_iter()
        .map(|(at, group)| (at, text(group)))
        .collect()
}

/// The terms of `kind` that the parsed terms of `text` hold, each with
/// the index of the written term it came from, in the order they are
/// written. Text that does not parse holds none.
pub(crate) fn written(text: &str, kind: Kind) -> Vec<(usize, Term)> {
    let Ok(terms) = Query::parse_terms(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, (_, query)) in terms.iter().enumerate() {
        let Some((negated, names)) = query.names_of(kind) else {
            continue;
        };
        for (j, name) in names.into_iter().enumerate() {
            let conn = match (j, negated) {
                (0, false) => Conn::And,
                (0, true) => Conn::Not,
                _ => Conn::Or,
            };
            out.push((
                i,
                Term {
                    name: name.to_vec(),
                    conn,
                },
            ));
        }
    }
    out
}

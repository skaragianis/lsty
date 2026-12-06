//! The projects and contexts a panel filters by, each with the connective
//! that joins its term to those chosen before it, and the filter text they
//! read as.

use lsty_core::{
    query::{Names, Query, write_name},
    todotxt::Kind,
};

/// A filter's terms, as written, each with the query it alone parses to.
pub(crate) type Terms = [(String, Query)];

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

/// The terms of `active` in groups: a term that is not an alternative
/// starts a group, and the alternatives after it join it.
fn groups(active: &[Term]) -> Vec<&[Term]> {
    let mut out: Vec<(usize, &[Term])> = Vec::new();
    for (i, term) in active.iter().enumerate() {
        match out.last_mut() {
            Some((at, group)) if term.conn == Conn::Or => {
                *group = &active[*at..=i];
            }
            _ => out.push((i, &active[i..=i])),
        }
    }
    out.into_iter().map(|(_, group)| group).collect()
}

/// The terms of the filter text that the active projects or contexts read
/// as, `@a|@b @c -@d`, each as written, a name quoted when it must be to
/// read back as itself, with the query it stands for.
pub(crate) fn terms(kind: Kind, active: &[Term]) -> Vec<(String, Query)> {
    let term = |group: &[Term]| {
        let negated = group[0].conn == Conn::Not;
        let written: Vec<String> =
            group.iter().map(|t| write_name(kind, &t.name)).collect();
        let minus = if negated { "-" } else { "" };
        let names = group.iter().map(|t| t.name.as_slice());
        (
            format!("{minus}{}", written.join("|")),
            Query::names(kind, names, negated),
        )
    };
    groups(active).into_iter().map(term).collect()
}

/// The terms of `kind` that `terms` (a filter's own terms, already
/// parsed) hold, in the order they are written, after the index of the
/// written term each came from.
pub(crate) fn written(terms: &Terms, kind: Kind) -> (Vec<usize>, Vec<Term>) {
    let mut out = Vec::new();
    for (i, (_, query)) in terms.iter().enumerate() {
        let Some(Names { negated, names }) = query.names_of(kind) else {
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
    out.into_iter().unzip()
}

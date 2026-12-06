use super::model::{Query, Term, Test};

/// The text of the built-in `Doing` filter, which a click on the doing
/// count of the status line sets.
pub const DOING_FILTER: &str = "is:doing";

/// Whether a term of names excludes them, and the names.
#[derive(Debug, PartialEq, Eq)]
pub struct Names<'a> {
    /// Whether the term excludes the names.
    pub negated: bool,
    /// The names.
    pub names: Vec<&'a [u8]>,
}

impl Query {
    /// The narrowing filters, in the order the Filters panel lists them:
    /// `Today`, `Overdue`, `Upcoming`, `Doing`, `Waiting`, `No project` and
    /// `Won't do`, each with the filter text it stands for. `upcoming_days`
    /// (1 to 9999) is how far `Upcoming` looks ahead.
    #[must_use]
    pub fn builtins(upcoming_days: u64) -> [(&'static str, String); 7] {
        let text = |text: &str| text.to_owned();
        [
            ("Today", text("due:today|completed:today")),
            ("Overdue", text("is:overdue")),
            (
                "Upcoming",
                format!("due:>=today due:<=+{upcoming_days}d is:open"),
            ),
            ("Doing", text(DOING_FILTER)),
            ("Waiting", text("is:blocked")),
            ("No project", text("-+")),
            ("Won't do", text("is:wontdo")),
        ]
    }

    /// The query of one project or context name and its subtree.
    pub fn name(kind: crate::todotxt::Kind, name: &[u8]) -> Self {
        Self::names(kind, [name], false)
    }

    /// The query of one term: any of `names` with their subtrees, or
    /// none of them when `negated`.
    pub fn names<'a>(
        kind: crate::todotxt::Kind,
        names: impl IntoIterator<Item = &'a [u8]>,
        negated: bool,
    ) -> Self {
        let alts = names
            .into_iter()
            .map(|n| super::atom::named(kind, n))
            .collect();
        Self {
            terms: vec![Term { negated, alts }],
            warnings: Vec::new(),
        }
    }

    /// The negation and the names of a query that [`Query::names`]
    /// could build for `kind`: one term whose alternatives are all named
    /// projects, or all named contexts.
    pub fn names_of(&self, kind: crate::todotxt::Kind) -> Option<Names<'_>> {
        let [term] = self.terms.as_slice() else {
            return None;
        };
        let names = term.alts.iter().map(|alt| {
            if let Test::Token { kind: k, name } = &alt.test
                && *k == kind
                && !name.is_empty()
            {
                Some(name.as_slice())
            } else {
                None
            }
        });
        let names = names.collect::<Option<_>>()?;
        Some(Names {
            negated: term.negated,
            names,
        })
    }
}

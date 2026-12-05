//! A filter text, parsed once where it comes in: its terms as written,
//! each with the query that term alone parses to, and the query of the
//! whole text, so that showing it, matching with it and acting on its
//! terms never read the text again.

use lsty_core::{errs::Error, query::Query};

/// A filter text, parsed once. The empty text parses to no terms.
#[derive(Clone, Debug, Default)]
pub(crate) struct Filter {
    text: String,
    /// The terms as written, each with the query it alone parses to, in
    /// the order they are written.
    terms: Vec<(String, Query)>,
    /// What every term together matches.
    query: Query,
}

impl Filter {
    /// Parses `text`, trimmed, or the error that says why it does not.
    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        let text = text.trim();
        let terms = Query::parse_terms(text)?;
        let terms = terms.into_iter().map(|(t, q)| (t.to_owned(), q));
        Ok(Self {
            text: text.to_owned(),
            ..Self::of(terms.collect())
        })
    }

    /// The filter of `terms`, already parsed, written one space apart.
    fn of(terms: Vec<(String, Query)>) -> Self {
        let words: Vec<&str> = terms.iter().map(|(w, _)| w.as_str()).collect();
        Self {
            text: words.join(" "),
            query: Query::and(terms.iter().map(|(_, q)| q.clone())),
            terms,
        }
    }

    /// This filter with its terms at `at` replaced by `with`, in the
    /// place of the first of them, or `with` at the end when `at` is
    /// empty.
    pub(crate) fn splice(
        &self,
        at: &[usize],
        with: Vec<(String, Query)>,
    ) -> Self {
        let start = at.iter().min().copied().unwrap_or(self.terms.len());
        let mut terms = Vec::new();
        for (i, term) in self.terms.iter().enumerate() {
            if i == start {
                terms.extend(with.iter().cloned());
            }
            if !at.contains(&i) {
                terms.push(term.clone());
            }
        }
        if start == self.terms.len() {
            terms.extend(with);
        }
        Self::of(terms)
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The terms as written, each with the query it alone parses to, in
    /// the order they are written.
    pub(crate) fn terms(&self) -> &[(String, Query)] {
        &self.terms
    }

    /// What every term together matches.
    pub(crate) fn query(&self) -> &Query {
        &self.query
    }
}

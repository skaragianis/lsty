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
        let query = Query::and(terms.iter().map(|(_, q)| q.clone()));
        Ok(Self {
            text: text.to_owned(),
            terms: terms.into_iter().map(|(t, q)| (t.to_owned(), q)).collect(),
            query,
        })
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

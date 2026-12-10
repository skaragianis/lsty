//! What follows the message of a refusal on the status line.

use lsty_cli::Places;
use lsty_core::{config::Hidden, errs};

use crate::sidebar::TOGGLES;

/// What follows a refusal on the status line: the hint of the core, or for
/// a twin the lines it is on, named once the list they were read from
/// shows.
pub(crate) enum Hint {
    Said(errs::Msg),
    Twin(Vec<errs::At>),
}

impl Hint {
    /// The hint of `e`, which the tail words as the TUI does. For a twin,
    /// the line the hint names first comes first, then every line of the
    /// id, by its place in the list the core read.
    pub(crate) fn of(e: &errs::Error) -> Option<Self> {
        let hint = e.hint_said()?;
        if e.code() != errs::Code::Ambiguous {
            return Some(Self::Said(hint.clone()));
        }
        let named = errs::Msg::first_name(hint).and_then(|n| {
            let Some(errs::Place::Read(nr)) = n.place else {
                return None;
            };
            Some(errs::At {
                source: n.source,
                nr,
            })
        });
        let refs = match e.field("refs") {
            Some(errs::Field::Refs(refs)) => refs.as_slice(),
            _ => &[],
        };
        let lines = refs.iter().map(|r| errs::At {
            source: r.source,
            nr: r.nr,
        });
        Some(Self::Twin(named.into_iter().chain(lines).collect()))
    }

    /// The hint with only the lines of a twin that `renames`, those whose
    /// id may change.
    pub(crate) fn renaming(self, renames: impl Fn(&errs::At) -> bool) -> Self {
        match self {
            Self::Twin(lines) => Self::Twin(
                lines.into_iter().filter(|at| renames(at)).collect(),
            ),
            Self::Said(_) => self,
        }
    }

    /// What follows the message, a hint worded by `said`. `:id` takes a
    /// twin by its row in `places`, else by its line of the done file. A
    /// twin of todo.txt no row shows is first brought into view: by the
    /// switch `hiding` names for it, else by clearing the filter.
    pub(crate) fn tail(
        &self,
        places: &Places,
        hiding: impl Fn(&errs::At) -> Option<Hidden>,
        said: impl Fn(&errs::Msg) -> String,
    ) -> String {
        let lines = match self {
            Self::Said(hint) => {
                let said = said(hint);
                return if said.is_empty() {
                    said
                } else {
                    format!(" — {said}")
                };
            }
            Self::Twin(lines) => lines,
        };
        let row = lines.iter().find_map(|at| places.get(at));
        let done = || {
            let at =
                lines.iter().find(|at| at.source == errs::Source::Done)?;
            Some(at.source.numbered(at.nr))
        };
        if let Some(at) = row.map(usize::to_string).or_else(done) {
            return format!(" — :id {at} gives one a new id");
        }
        let switch = lines.first().and_then(hiding).and_then(|what| {
            TOGGLES
                .iter()
                .find(|(w, _)| *w == what)
                .map(|(_, name)| name)
        });
        let step = switch.map_or_else(
            || "gc".to_owned(),
            |name| format!("the {name} switch in [5] Filters"),
        );
        format!(", none shown — {step} shows them")
    }
}

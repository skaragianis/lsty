//! What follows the message of a refusal on the status line.

use lsty_cli::Places;
use lsty_core::{
    config::Hidden,
    errs::{self, Clause, Screen, Shown},
};

/// What follows a refusal on the status line: the hint of the core, or for
/// a twin the lines it is on, or the line of a task whose own id finds
/// none, named once the list they were read from shows.
pub(crate) enum Hint {
    Said(errs::Msg),
    Twin(Vec<errs::At>),
    Renew(errs::At),
}

impl Hint {
    /// The hint of `e`, which the tail words as the TUI does. For a twin,
    /// the line the hint names first comes first, then every line of the
    /// id, by its place in the list the core read.
    pub(crate) fn of(e: &errs::Error) -> Option<Self> {
        let hint = e.hint_said()?;
        let at = |n: &errs::Name| match n.place {
            Some(errs::Place::Read(nr)) => Some(errs::At {
                source: n.source,
                nr,
            }),
            _ => None,
        };
        if let Some(Clause::Hint(errs::Hint::RenewId(name, _))) =
            hint.clauses().first()
            && let Some(at) = at(name)
        {
            return Some(Self::Renew(at));
        }
        if e.code() != errs::Code::Ambiguous {
            return Some(Self::Said(hint.clone()));
        }
        let refs = match e.field("refs") {
            Some(errs::Field::Refs(refs)) => refs.as_slice(),
            _ => &[],
        };
        let lines = refs.iter().map(|r| errs::At {
            source: r.source,
            nr: r.nr,
        });
        let named = errs::Msg::first_name(hint).and_then(|n| at(&n));
        Some(Self::Twin(named.into_iter().chain(lines).collect()))
    }

    /// The hint with only the lines of a twin that `renames`, those whose
    /// id may change.
    pub(crate) fn renaming(self, renames: impl Fn(&errs::At) -> bool) -> Self {
        match self {
            Self::Twin(lines) => Self::Twin(
                lines.into_iter().filter(|at| renames(at)).collect(),
            ),
            Self::Said(_) | Self::Renew(_) => self,
        }
    }

    /// What follows the message, a hint placed by `said`. `:id` takes the
    /// twin the hint names first (the line acted on) by its row in
    /// `places`, else by its line of the done file; else another twin by
    /// its row, then by its line of the done file. A twin of todo.txt no
    /// row shows is first brought into view: by the
    /// switch `hiding` names for it, else by clearing the filter. A renewal
    /// names its line by its row, else by its line.
    pub(crate) fn tail(
        &self,
        places: &Places,
        hiding: impl Fn(&errs::At) -> Option<Hidden>,
        said: impl Fn(&errs::Msg) -> errs::Msg,
    ) -> errs::Msg {
        let lines = match self {
            Self::Said(hint) => {
                let mut said = said(hint);
                if let Some(first) = said.clauses_mut().first_mut()
                    && let Clause::Hint(hint) = first
                {
                    *first = Clause::Tail(hint.clone());
                }
                return said;
            }
            Self::Twin(lines) => lines,
            Self::Renew(at) => {
                let row = places.get(at).map(|&row| Shown::Row(row));
                let shown =
                    row.unwrap_or_else(|| Shown::unrowed(at.source, at.nr));
                return Clause::Screen(Screen::RenewId(shown)).into();
            }
        };
        let row = |at: &errs::At| places.get(at).map(|&row| Shown::Row(row));
        let done = |at: &errs::At| {
            (at.source == errs::Source::Done).then_some(Shown::Done(at.nr))
        };
        let first = lines.first().and_then(|at| row(at).or_else(|| done(at)));
        let any = || lines.iter().find_map(row);
        if let Some(at) =
            first.or_else(any).or_else(|| lines.iter().find_map(done))
        {
            return Clause::Screen(Screen::NewId(at)).into();
        }
        Clause::Screen(Screen::Hidden(lines.first().and_then(hiding))).into()
    }
}

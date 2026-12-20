//! What follows the message of a refusal on the status line.

use lsty_cli::Places;
use lsty_core::{
    config::Hidden,
    errs::{self, Clause, Screen, Shown},
};

/// What follows a refusal on the status line: the hint of the core, or for
/// a twin the line acted on, none when its id was looked up, and the lines
/// it is on in file order, or the line of a task whose own id finds none,
/// named once the list they were read from shows. Each line of a twin is
/// a twin, so `:id` may change it.
pub(crate) enum Hint {
    Said(errs::Msg),
    Twin {
        acted: Option<errs::At>,
        lines: Vec<errs::At>,
    },
    Renew(errs::At),
}

impl Hint {
    /// The hint of `e`, which the tail words as the TUI does, its lines by
    /// their places in the list the core read. A refusal that names the
    /// other lines of a twin is of a task acted on, the one its hint names.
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
        let others =
            |c: &Clause| matches!(c, Clause::Twins(_, _, x) if !x.is_empty());
        let acted = e.said().clauses().iter().any(others);
        let acted = acted.then(|| errs::Msg::first_name(hint)).flatten();
        Some(Self::Twin {
            acted: acted.and_then(|n| at(&n)),
            lines: lines.collect(),
        })
    }

    /// What follows the message, a hint placed by `said`. `:id` takes the
    /// line acted on, never another twin, or the first line of an id looked
    /// up that it can take: by its row in `places`, else by its line of the
    /// done file. A line of todo.txt no row shows is first brought into
    /// view: by the switch `hiding` names for it, else by clearing the
    /// filter, and it says so when another twin is a row. A renewal names
    /// its line by its row, else by its line.
    pub(crate) fn tail(
        &self,
        places: &Places,
        hiding: impl Fn(&errs::At) -> Option<Hidden>,
        said: impl Fn(&errs::Msg) -> errs::Msg,
    ) -> errs::Msg {
        let (acted, lines) = match self {
            Self::Said(hint) => {
                let mut said = said(hint);
                if let Some(first) = said.clauses_mut().first_mut()
                    && let Clause::Hint(hint) = first
                {
                    *first = Clause::Tail(hint.clone());
                }
                return said;
            }
            Self::Twin { acted, lines } => (acted.as_ref(), lines),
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
        let typed = |at: &errs::At| row(at).or_else(|| done(at));
        let named = acted.map_or_else(|| lines.iter().find_map(typed), typed);
        if let Some(at) = named {
            return Clause::Screen(Screen::NewId(at)).into();
        }
        let other = lines.iter().any(|at| places.get(at).is_some());
        let hidden = acted.or_else(|| lines.first()).and_then(hiding);
        Clause::Screen(Screen::Hidden(hidden, other)).into()
    }
}

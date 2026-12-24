//! What follows the message of a refusal on the status line.

use std::iter::once;

use lsty_cli::Places;
use lsty_core::errs::{self, Clause, Screen, Show, Shown};

/// What follows a refusal on the status line: the hint of the core, or for
/// a twin the line its step is of, and the lines after it that the step may
/// take instead, those of an id looked up, or the line of a task that needs
/// a new id, named once the list they were read from shows. Each line of a
/// twin is a twin, so `:id` may change it. `Renew` is of a task whose own id
/// finds none, or, `shared`, of one another line has too.
pub(crate) enum Hint {
    Said(errs::Msg),
    Twin(errs::At, Vec<errs::At>),
    Renew { at: errs::At, shared: bool },
}

impl Hint {
    /// The hint of `e`, which the tail words as the TUI does, its lines by
    /// their places in the list the core read.
    pub(crate) fn of(e: &errs::Error) -> Option<Self> {
        let hint = e.hint_said()?;
        let twins = e.code() == errs::Code::Ambiguous;
        let renewed = match hint.clauses().first() {
            Some(Clause::Hint(errs::Hint::RenewId(name, _))) => {
                Some((name, false))
            }
            Some(Clause::Hint(errs::Hint::NewId(name, _))) if !twins => {
                Some((name, true))
            }
            _ => None,
        };
        if let Some((name, shared)) = renewed
            && let Some(at) = at(name)
        {
            return Some(Self::Renew { at, shared });
        }
        if !twins {
            return Some(Self::Said(hint.clone()));
        }
        Self::twin(e, hint)
    }

    /// The hint of the twin refusal `e`, whose core hint is `hint`. One that
    /// names the other lines of the twin is of a task acted on: its hint
    /// names that one, or one of the others, whose new id lets an
    /// interrupted move finish.
    fn twin(e: &errs::Error, hint: &errs::Msg) -> Option<Self> {
        let others =
            |c: &Clause| matches!(c, Clause::Twins(_, _, x) if !x.is_empty());
        if e.said().clauses().iter().any(others) {
            let step = at(&errs::Msg::first_name(hint)?)?;
            return Some(Self::Twin(step, Vec::new()));
        }
        let Some(errs::Field::Refs(refs)) = e.field("refs") else {
            return None;
        };
        let mut lines = refs.iter().map(|r| errs::At {
            source: r.source,
            nr: r.nr,
        });
        Some(Self::Twin(lines.next()?, lines.collect()))
    }

    /// What follows the message, a hint placed by `said`. `:id` takes the
    /// line its step is of, never another twin, or the first line of an id
    /// looked up that it can take: by its row in `places`, else by its line
    /// of the done file. When it can take none, the steps `show` gives show
    /// that line, or the first. A command that would name a task by a line
    /// or words gives way to the step that shows it. A renewal names its
    /// line by its row, else by its line. Either `:id` comes after the `esc`
    /// times `<Esc>` that end the selection it would be of.
    pub(crate) fn tail(
        &self,
        (places, esc): (&Places, usize),
        show: impl Fn(Option<&errs::At>) -> Show,
        said: impl Fn(&errs::Msg) -> errs::Msg,
    ) -> errs::Msg {
        let lone = |at: Option<errs::At>| {
            Clause::Screen(Screen::Hidden(show(at.as_ref())))
        };
        let shown = |at: &errs::At| {
            let row = places.get(at).map(|&row| Shown::Row(row));
            row.unwrap_or_else(|| Shown::unrowed(at.source, at.nr))
        };
        let screen = match self {
            Self::Said(hint) => {
                let mut said = said(hint);
                if let Some(first) = said.clauses_mut().first_mut()
                    && let Clause::Hint(hint) = first
                {
                    let hint = hint.clone();
                    // `NowOn` is no command: it tells the lines
                    let command = !matches!(hint, errs::Hint::NowOn(..));
                    let lost = first
                        .names_mut()
                        .into_iter()
                        .find(|n| n.shown.as_ref().is_some_and(|s| !s.typed()))
                        .filter(|_| command)
                        .map(|n| at(n));
                    *first = lost.map_or(Clause::Tail(hint), lone);
                }
                return said;
            }
            Self::Twin(step, rest) => {
                let mut lines = once(step).chain(rest).map(shown);
                lines.find(Shown::typed).map_or_else(
                    || Screen::Shows(show(Some(step)), shown(step)),
                    |at| Screen::NewId(at, esc),
                )
            }
            Self::Renew { at, shared } => match shown(at) {
                named if !named.typed() => return lone(Some(*at)).into(),
                named if *shared => Screen::NewId(named, esc),
                named => Screen::RenewId(named, esc),
            },
        };
        Clause::Screen(screen).into()
    }
}

/// The line `n` was read on.
fn at(n: &errs::Name) -> Option<errs::At> {
    match n.place {
        Some(errs::Place::Read(nr)) => Some(errs::At {
            source: n.source,
            nr,
        }),
        _ => None,
    }
}

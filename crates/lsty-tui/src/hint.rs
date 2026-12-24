//! What follows the message of a refusal on the status line.

use lsty_cli::Places;
use lsty_core::errs::{self, Clause, Screen, Show, Shown, Unseen};

/// What follows a refusal on the status line: the hint of the core, or for
/// a twin the line acted on, none when its id was looked up, and the lines
/// it is on in file order, or the line of a task that needs a new id,
/// named once the list they were read from shows. Each line of a twin is
/// a twin, so `:id` may change it. `Renew` is of a task whose own id finds
/// none, or, `shared`, of one another line has too.
pub(crate) enum Hint {
    Said(errs::Msg),
    Twin {
        acted: Option<errs::At>,
        lines: Vec<errs::At>,
    },
    Renew {
        at: errs::At,
        shared: bool,
    },
}

impl Hint {
    /// The hint of `e`, which the tail words as the TUI does, its lines by
    /// their places in the list the core read. A refusal that names the
    /// other lines of a twin is of a task acted on, the one its hint names.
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
    /// done file. A command that would name a task by a line or words gives
    /// way to the step that shows it. A line of todo.txt no row shows is
    /// first brought into view by the steps `show` gives for it, and it says
    /// so when another line of todo.txt with its id is a row, which
    /// `twin_shown` tells. A renewal names its line by its row, else by its
    /// line. Either `:id` comes after the `esc` times `<Esc>` that end the
    /// selection it would be of.
    pub(crate) fn tail(
        &self,
        (places, esc, twin_shown): (
            &Places,
            usize,
            impl FnOnce(&errs::At) -> bool,
        ),
        show: impl Fn(Option<&errs::At>) -> Show,
        said: impl Fn(&errs::Msg) -> errs::Msg,
    ) -> errs::Msg {
        let hidden = |at: Option<errs::At>, unseen| {
            Clause::Screen(Screen::Hidden(show(at.as_ref()), unseen))
        };
        let lone = |at| hidden(at, Unseen::Lone);
        let (acted, lines) = match self {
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
            Self::Twin { acted, lines } => (acted.as_ref(), lines),
            Self::Renew { at, shared } => {
                let row = places.get(at).map(|&row| Shown::Row(row));
                let shown =
                    row.unwrap_or_else(|| Shown::unrowed(at.source, at.nr));
                if !shown.typed() {
                    return lone(Some(*at)).into();
                }
                let screen = if *shared {
                    Screen::NewId(shown, esc)
                } else {
                    Screen::RenewId(shown, esc)
                };
                return Clause::Screen(screen).into();
            }
        };
        let row = |at: &errs::At| places.get(at).map(|&row| Shown::Row(row));
        let done = |at: &errs::At| {
            (at.source == errs::Source::Done).then_some(Shown::Done(at.nr))
        };
        let typed = |at: &errs::At| row(at).or_else(|| done(at));
        let named = acted.map_or_else(|| lines.iter().find_map(typed), typed);
        if let Some(at) = named {
            return Clause::Screen(Screen::NewId(at, esc)).into();
        }
        let other = acted.is_some_and(twin_shown);
        let unseen = if other { Unseen::Acted } else { Unseen::All };
        hidden(acted.or_else(|| lines.first()).copied(), unseen).into()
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

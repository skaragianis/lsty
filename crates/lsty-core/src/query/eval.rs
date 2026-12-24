use std::cmp::Ordering;

use jiff::Timestamp;

use super::model::{
    Alt, Category, Context, Field, Op, Query, StateTest, Term, Test,
};
use crate::{
    dates::{Date, Fuzzy},
    errs::Fail,
    list::{Snapshot, State, Task},
    todotxt::Line,
};

/// What an alternative reads: the snapshot, the task and the context.
struct Subject<'a> {
    snap: &'a Snapshot,
    task: &'a Task,
    ctx: &'a Context<'a>,
}

/// `names` without repeats, in order.
fn distinct(names: Vec<Fail>) -> Vec<Fail> {
    let mut kept: Vec<Fail> = Vec::new();
    for name in names {
        if !kept.contains(&name) {
            kept.push(name);
        }
    }
    kept
}

impl Query {
    /// The query that holds when every one of `queries` holds.
    pub fn and(queries: impl IntoIterator<Item = Self>) -> Self {
        let (mut terms, mut warnings) = (Vec::new(), Vec::new());
        for query in queries {
            terms.extend(query.terms);
            warnings.extend(query.warnings);
        }
        Self {
            terms,
            warnings: distinct(warnings),
        }
    }

    /// Warnings about words of the filter that read as text but look
    /// like operators.
    pub fn warnings(&self) -> &[Fail] {
        &self.warnings
    }

    /// Whether `task`, which comes from `snap`, satisfies every term.
    pub fn matches(
        &self,
        snap: &Snapshot,
        task: &Task,
        ctx: &Context<'_>,
    ) -> bool {
        let subject = Subject { snap, task, ctx };
        self.terms.iter().all(|t| t.matches(&subject))
    }

    /// Whether no negated term shuts `task`, which comes from `snap`,
    /// out: the terms that are not negated are not asked.
    pub fn admits(
        &self,
        snap: &Snapshot,
        task: &Task,
        ctx: &Context<'_>,
    ) -> bool {
        let subject = Subject { snap, task, ctx };
        self.terms.iter().all(|t| !t.negated || t.matches(&subject))
    }

    /// Whether a term is not negated, so that [`Query::matches`] asks
    /// more than [`Query::admits`].
    pub fn narrows(&self) -> bool {
        self.terms.iter().any(|t| !t.negated)
    }

    /// The categories the query asks for in a term that is not negated,
    /// in the order the variants of [`Category`] are declared.
    pub fn overrides(&self) -> Vec<Category> {
        Category::ALL
            .into_iter()
            .filter(|&c| self.asks_for(c))
            .collect()
    }

    /// Whether an alternative of a term that is not negated names `cat`.
    pub fn asks_for(&self, cat: Category) -> bool {
        self.terms.iter().any(|t| {
            !t.negated && t.alts.iter().any(|a| a.category == Some(cat))
        })
    }
}

impl Term {
    fn matches(&self, subject: &Subject<'_>) -> bool {
        let hit = self.alts.iter().any(|a| a.matches(subject));
        hit != self.negated
    }
}

impl Alt {
    fn matches(&self, subject: &Subject<'_>) -> bool {
        let line = subject.snap.line(subject.task);
        match &self.test {
            Test::Token { kind, name } => line.carries(*kind, name),
            Test::Word(word) => word.found_in(line.description()),
            Test::Tag { text, colon, first } => {
                line.has_tag(text, *colon, *first)
            }
            Test::State(state) => state_holds(*state, subject),
            Test::Priority { lo, hi } => in_priority(line, *lo, *hi),
            Test::HasDate(field) => field_date(*field, subject).is_some(),
            Test::Date { field, op, when } => {
                compare(*field, *op, *when, subject)
            }
        }
    }
}

fn in_priority(line: &Line, lo: u8, hi: u8) -> bool {
    line.effective_priority()
        .is_some_and(|p| (lo..=hi).contains(&p.letter()))
}

fn state_holds(state: StateTest, subject: &Subject<'_>) -> bool {
    let task = subject.task;
    match state {
        StateTest::Open => task.state() != State::Done,
        StateTest::Done => task.state() == State::Done,
        StateTest::Wontdo => subject.snap.is_wontdo(task),
        StateTest::Doing => task.state() == State::Doing,
        StateTest::Blocked => task.blocked(),
        StateTest::Later => task.later(),
        StateTest::Overdue => task.overdue,
        StateTest::Archived => task.source() == crate::errs::Source::Done,
        StateTest::Dangling => task.has_dangling(),
        StateTest::Stale => task.stale(),
    }
}

/// The date of the first tag called `key`, when it is a real date.
fn tag_date(line: &Line, key: &[u8]) -> Option<Date> {
    let tok = line.tokens().find(|t| t.is_tag(key))?;
    Date::parse(std::str::from_utf8(tok.value).ok()?)
}

/// The date of a task's field. An instant whose local date is outside
/// the calendar still has a date: it lies before or after all of them.
#[derive(Clone, Copy)]
enum Have {
    On(Date),
    Before,
    After,
}

fn field_date(field: Field, subject: &Subject<'_>) -> Option<Have> {
    let line = subject.snap.line(subject.task);
    let on = |date: Option<Date>| date.map(Have::On);
    match field {
        Field::Due => on(tag_date(line, b"due")),
        Field::Threshold => on(tag_date(line, b"t")),
        Field::Created => on(Date::parse(line.created()?)),
        Field::Completed => on(Date::parse(line.completed()?)),
        Field::Started => Some(instant_date(subject.task.started()?, subject)),
        Field::Ended => Some(instant_date(subject.task.ended()?, subject)),
    }
}

fn instant_date(at: Timestamp, subject: &Subject<'_>) -> Have {
    let zone = subject.ctx.zone;
    if let Some(date) = Date::local(at, zone) {
        return Have::On(date);
    }
    let before = zone.to_datetime(at).date().year().is_negative();
    if before { Have::Before } else { Have::After }
}

/// How `have` stands to the date `when` names today, or `None` when
/// that date does not exist.
fn order(have: Have, when: Fuzzy, today: Date) -> Option<Ordering> {
    let want = when.on(today)?;
    Some(match have {
        Have::Before => Ordering::Less,
        Have::After => Ordering::Greater,
        Have::On(date) => date.cmp(&want),
    })
}

fn compare(field: Field, op: Op, when: Fuzzy, subject: &Subject<'_>) -> bool {
    let Some(have) = field_date(field, subject) else {
        return false;
    };
    let Some(found) = order(have, when, subject.ctx.today) else {
        return false;
    };
    match op {
        Op::Lt => found.is_lt(),
        Op::Le => found.is_le(),
        Op::Gt => found.is_gt(),
        Op::Ge => found.is_ge(),
        Op::Eq => found.is_eq(),
    }
}

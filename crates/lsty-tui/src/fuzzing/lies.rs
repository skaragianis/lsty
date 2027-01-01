//! The lie gate: each clause a press says, with one part changed so that
//! its words are false on that press, fails the checks that hold what the
//! press said ([`Side::judge`]). A lie that does not fail names a part of the
//! words no check holds.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    panic::{AssertUnwindSafe, catch_unwind},
};

use jiff::civil::Date;
use lsty_core::{
    errs::{
        self, Added, After, Back, Before, Clause as C, Count, Did, Fixed,
        Losses, Lsty, Notice, Of as O, Pass, Phrase, Reach, Screen, Show,
        Shown, Source, TaskWords, Tasks, Verb, Waits, Way, Words, render_all,
    },
    priority::Priority,
    todotxt::{Holder, Line, Nr, Tags, TokenView},
};

use super::{
    Action, At as List, Files, Kind, Message, Press, Rows, Side,
    claims::shut_held,
    clip::Links,
    failed::quietly,
    has_id, line_at, own,
    said::{ClauseKind, KindName, Shut},
};
use crate::{said::shown, sidebar::TOGGLES};

mod parts;

use parts::{Leaf, Part, Slot, Typed, Unchecked, parts};

#[cfg(test)]
#[path = "lies_tests.rs"]
mod tests;

/// A lie: what it changes of the clause it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Lie {
    AllDoneOverNone,
    DueTodayOverNone,
    NoLinkOverNone,
    NoLinkOnWrite,
    /// A task the clause names, named by an id no file holds.
    NameId,
    /// A task the clause names, named by another row ([`other_row`]).
    NameRow,
    /// A task the clause names by a row, named by the line that row shows
    /// (`line N`, `done:N`) on the list the clause reads it on.
    NameLine,
    /// A file, named `zz9.txt`.
    FileName,
    /// A file, said as the other file of the list.
    FileOther,
    /// No lie: a part the words leave out, changed; the gate fails if the
    /// words change with it.
    NotInWords,
    DeletedAsStopped,
    StoppedAsDeleted,
    StoppedAsStarted,
    IsDoneAsIsArchived,
    IsDoneAsAlreadyThere,
    IsDoneAsStampByText,
    IsDoneAsWouldBeEmpty,
    IsArchivedAsIsDone,
    AlreadyThereAsAlreadyAtTop,
    StampByTextAsIsDone,
    WouldBeEmptyAsIsDone,
    SeriesEndedAsBadRec,
    BadRecAsSeriesEnded,
    DeprioritizedAsNoPriority,
    StartedAsStartedBy,
    StartedAsStopped,
    StartedByHolder,
    StartedByText,
    ResumedText,
    DoneText,
    DoneAsWontDo,
    DueDate,
    WaitsHow,
    StoppedHolder,
    LineText,
    HasNoAsUntagged,
    HasNoTag,
    UntaggedTag,
    TaggedTag,
    AlreadyHasTag,
    ResetWas,
    ResetTag,
    /// Each tag a note says was not kept, said with the value `zzz`.
    NotDatesToken,
    NotDatesAsNotValid,
    NotValidToken,
    NotValidAsNotDates,
    /// A tag a note says was not kept, said as a word the line holds.
    ValueHeld,
    /// A tag a note says was not kept, said as a `due:` or `t:` with a date
    /// that a line holds.
    ValueDate,
    /// A tag a note says was not kept, said as a `rec:` with a recurrence
    /// that a line holds.
    ValueRec,
    FirstCountsTag,
    FirstWas,
    IsIdId,
    IsIdUnchanged,
    IsNowIdId,
    IsNowIdWas,
    AlreadyHasIdId,
    ReopenedAsIsDone,
    BackHolder,
    YoursAgainAsTo,
    NoBackAsTo,
    /// Yours again said now yours, and back.
    YoursSwapped,
    PassReason,
    PassDue,
    PrioritizedAsHas,
    PrioritizedPriority,
    ReprioritizedSwapped,
    ReprioritizedFrom,
    ReprioritizedTo,
    HasPriorityPriority,
    AddedHow,
    AddedText,
    AddedId,
    NextAddedText,
    NextAddedDue,
    ClaimIsAsWas,
    ClaimWasAsTakenOver,
    ClaimHolder,
    ClaimYours,
    ClaimSince,
    MovedAsBack,
    MovedBackAsTo,
    RelinkedAsUnblocked,
    UnblockedAsRelinked,
    FollowedId,
    CycleCut,
    /// Whether the files hold the loop, or the write would close it.
    CycleThere,
    BlockedCycle,
    BlockerText,
    TwinsCount,
    TwinsId,
    /// The id of `IdInBoth`; that of an id on lines of both files before
    /// the key and not after, no seed says (`twins_tests.rs` holds it).
    InBothId,
    IdOnLinesOfCount,
    IdOnLinesOfId,
    IdTakenId,
    UnrestoredId,
    UnrestoredAsDependentGone,
    DependentChangedAsGone,
    DependentGoneAsChanged,
    DependentChangedCount,
    DependentGoneCount,
    TasksCount,
    TasksDidAs,
    TasksPassedAs,
    TasksChangedAs,
    TasksMovedAsChanged,
    PastedFirst,
    PastedSecond,
    PastedThird,
    YankedCount,
    NowOnId,
    SomeDoneAsSomeArchived,
    SomeArchivedAsSomeDone,
    ClosedAsArchived,
    ArchivedAsNoId,
    ArchivedAsIdFindsNone,
    NoIdAsIdFindsNone,
    IdFindsNoneAsNoId,
    HintKeys,
    HiddenSwitch,
    TakesNoTasksCommand,
    NoTaskHeld,
    RunVerb,
    RunAfter,
    RunPriority,
    HintExpect,
    HintWords,
    ByIdId,
    ByIdText,
    PriorityFirstPriority,
    KeptInPath,
    WayAs,
    WayCant,
}

/// What the gate saw over a run of seeds.
#[derive(Default)]
pub(crate) struct Gate {
    /// How many presses refused each lie, how many read none of it, and
    /// how many dropped it as said in the truth's words.
    pub(crate) said: BTreeMap<Told, [usize; 3]>,
}

/// A lie and the kind of clause it changes.
pub(crate) type Pair = (Lie, KindName);

impl Gate {
    /// Each lie made, with the kind of clause it changed.
    pub(crate) fn made(&self) -> BTreeSet<Pair> {
        self.said
            .keys()
            .map(|(lie, kind, _)| (*lie, kind.0))
            .collect()
    }

    /// Each lie made that some press refused or the reader could not read.
    pub(crate) fn judged(&self) -> BTreeSet<Pair> {
        let said = self.said.iter();
        (said.filter(|(_, [refused, unread, _])| refused + unread > 0))
            .map(|((lie, kind, _), _)| (*lie, kind.0))
            .collect()
    }
}

/// A lie as told: the lie, the kind of clause it changed and the class of
/// its key ([`Press::class`]).
pub(crate) type Told = (Lie, ClauseKind, &'static str);

thread_local! {
    /// What the gate saw, while a test runs it ([`gate`]).
    pub(crate) static GATE: RefCell<Option<Gate>> =
        const { RefCell::new(None) };
}

/// Judges each lie of what `side` said at `press`, the key `key`, while
/// [`GATE`] is on: one whose words are the truth's is dropped; one the
/// reader panics on is unread; else [`Side::judge`] over the files
/// (`files`) and rows (`now`) the truth held of refuses it, or the gate
/// fails, naming it and the key.
pub(super) fn gate(
    side: &Side,
    press: &Press<'_>,
    (now, files): (&Rows, [&Files; 2]),
    key: &str,
) {
    press.seen();
    if GATE.with_borrow(Option::is_none) {
        return;
    }
    let message = &side.model.message;
    let (truth, selected) = (message.said(), message.selected());
    let words =
        |said: &[errs::Msg]| render_all(said, shown, &Lsty::TUI, selected);
    let told = words(truth);
    // to name another dependent changed since is no lie
    let changed = side.clip.links.iter().flat_map(Links::changed);
    let mut about = spoken_of(truth, press, now);
    about.extend(changed.map(|(_, line)| &line[..]));
    let each = lies(truth, press, (now, &about));
    let same: Vec<_> = (each.iter())
        .map(|(lie, _, said)| {
            let same = words(said) == told;
            assert!(same || *lie != Lie::NotInWords, "in the words: {said:?}");
            same
        })
        .collect();
    let judged: Vec<_> = quietly(|| {
        (each.into_iter().zip(same))
            .filter_map(|((lie, kind, said), same)| {
                let column = if same {
                    DROPPED
                } else {
                    judge(side, press, &said, (now, files))
                };
                (lie != Lie::NotInWords).then_some((lie, kind, column))
            })
            .collect()
    });
    let class = press.class();
    GATE.with_borrow_mut(|gate| {
        let Some(gate) = gate else { return };
        for (lie, kind, column) in judged {
            let told = (lie, kind, class);
            assert!(column != SURVIVED, "survived: {told:?}, {key}");
            gate.said.entry(told).or_default()[column] += 1;
        }
    });
}

/// The column of [`Gate::said`] the lie `said` at `press` is judged in:
/// unread when the reader panics on it, else refused when [`Side::judge`]
/// over the files (`files`) and rows (`now`) the truth held of panics.
fn judge(
    side: &Side,
    press: &Press<'_>,
    said: &[errs::Msg],
    (now, files): (&Rows, [&Files; 2]),
) -> usize {
    let read = || {
        let mut lied = Press {
            said: Message::of(said, side.model.message.selected()),
            closed: press.closed.clone(),
            ..*press
        };
        // as `pressed` names the truth's: a finished move named by a row no
        // file holds is refused by the reader, not a check
        lied.name_tasks(now);
        lied
    };
    let Ok(lied) = catch_unwind(AssertUnwindSafe(read)) else {
        return UNREAD;
    };
    let judged = || side.judge(&lied, now, files);
    let refused = catch_unwind(AssertUnwindSafe(judged)).is_err();
    if refused { REFUSED } else { SURVIVED }
}

/// The columns of [`Gate::said`], and a lie no column holds.
const REFUSED: usize = 0;
const UNREAD: usize = 1;
const DROPPED: usize = 2;
const SURVIVED: usize = 3;

/// A lie, the kind of clause it changed and the message it is.
type Lied = (Lie, ClauseKind, Vec<errs::Msg>);

/// What a lie is made at: the press, the rows after it, and the lines the
/// press speaks of ([`spoken_of`]).
#[derive(Clone, Copy)]
struct At<'p, 'a> {
    press: &'p Press<'a>,
    now: &'p Rows,
    about: &'p [&'a [u8]],
    /// The list the first task of the clause is a row of ([`own`]).
    list: List,
}

/// Each lie of the message `truth` at `press`, which speaks of the lines
/// `about` ([`spoken_of`]), with the kind of clause it changed: each clause
/// read with one part changed ([`told_of`]), and the notices said over no
/// rows on a press over none.
pub(super) fn lies(
    truth: &[errs::Msg],
    press: &Press<'_>,
    (now, about): (&Rows, &[&[u8]]),
) -> Vec<Lied> {
    let mut lies = whole(press);
    let undo = press.aim == Some(Action::Undo);
    let at = At {
        press,
        now,
        about,
        list: List::After,
    };
    let mut starts = Vec::new();
    let read = Message::read(truth, press.said.selected, |at, n| {
        starts.push((at, n));
    });
    for (k, &((i, j), start)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(read.clauses.len(), |s| s.1);
        let made = read.clauses[start..end].first().map(|c| &c.kind);
        let c = &truth[i].clauses()[j];
        // a hint is of the clause it is read into
        let into = start.checked_sub(1).and_then(|p| read.clauses.get(p));
        let kind = made.or_else(|| into.map(|c| &c.kind));
        let sort = kind.map_or((KindName::Told, None), Kind::sort);
        let list = kind.map_or(List::After, |k| own(k, undo));
        let at = At { list, ..at };
        for (lie, clause) in told_of(c, kind, truth, &at) {
            let mut said = truth.to_vec();
            said[i].clauses_mut()[j] = clause;
            lies.push((lie, sort, said));
        }
    }
    lies
}

/// The lies of a whole message at `press`: the notices said over no rows on
/// a press over none, and on one that wrote, the refusal that no row links.
fn whole(press: &Press<'_>) -> Vec<Lied> {
    let mut over = if press.over.is_empty() {
        over_nothing()
    } else {
        Vec::new()
    };
    if press.files[0] != press.files[1] {
        let no_link = C::Screen(Screen::Notice(Notice::NoLink));
        over.push((Lie::NoLinkOnWrite, vec![no_link.into()]));
    }
    let kind = |said: &[errs::Msg]| {
        let read = Message::of(said, press.said.selected);
        let kind = read.clauses.first().map(|c| c.kind.sort());
        kind.unwrap_or((KindName::Told, None))
    };
    over.into_iter()
        .map(|(lie, said)| (lie, kind(&said), said))
        .collect()
}

/// The lies of the clause `c` of `truth`, read as `kind` (none: into no
/// clause at all), when a pass checks that kind: each part's ([`parts`])
/// and each sibling's ([`siblings`]), but one the message says elsewhere.
/// A form no pass checks is read as such a kind, and a part of a checked
/// clause with no lie fails, but of [`Kind::Over`], whose lies are the
/// message's ([`whole`]).
fn told_of(
    c: &C,
    kind: Option<&Kind>,
    truth: &[errs::Msg],
    at: &At<'_, '_>,
) -> Vec<(Lie, C)> {
    let checked = kind.is_none_or(Kind::checked);
    let name = at.press.name;
    let n = match parts(&mut c.clone()) {
        Ok(parts) if checked => parts.len(),
        Ok(_) => return Vec::new(),
        Err(Unchecked) => {
            assert!(!checked || kind.is_none(), "{kind:?} of {c:?}: {name}");
            return Vec::new();
        }
    };
    let over = matches!(kind, Some(Kind::Over(_)));
    let mut each = Vec::new();
    for k in 0..n {
        let lies = of_part(c, k, at);
        assert!(over || !lies.is_empty(), "no lie for {k} of {c:?}: {name}");
        each.extend(lies);
    }
    each.extend(siblings(c, at.press));
    let clauses = truth.iter().flat_map(errs::Msg::clauses);
    each.retain(|(_, lied)| !clauses.clone().any(|c| c == lied));
    each
}

/// The lies of the `k`th part of the clause `c`, each of a clone.
fn of_part(c: &C, k: usize, at: &At<'_, '_>) -> Vec<(Lie, C)> {
    let lie = |j| {
        let mut lied = c.clone();
        let mut parts = parts(&mut lied).ok()?;
        let lie = parts.swap_remove(k).lie(j, at)?;
        Some((lie, lied))
    };
    (0..).map_while(lie).collect()
}

/// `AllDone`, `DueToday` and `NoLink`, each said alone, of no rows.
fn over_nothing() -> Vec<(Lie, Vec<errs::Msg>)> {
    let over = [
        (
            Lie::AllDoneOverNone,
            Screen::AllDone(Reach::Key(Before::default())),
        ),
        (Lie::DueTodayOverNone, Screen::Notice(Notice::DueToday)),
        (Lie::NoLinkOverNone, Screen::Notice(Notice::NoLink)),
    ];
    let said = |n| vec![C::Screen(n).into()];
    over.into_iter().map(|(lie, n)| (lie, said(n))).collect()
}

/// An id no file holds.
const ID: &str = "zz9";
/// A text no line holds.
const TEXT: &str = "zzz";
/// A holder of no claim.
const HOLDER: &str = "agent9";
/// A day no line is due on.
const DAY: &str = "1999-01-01";

/// The keys a command or a key may come after.
const KEYS: [Before; 5] = [
    Before::Esc(0),
    Before::Esc(1),
    Before::Esc(2),
    Before::EscGv,
    Before::Discard,
];

/// A value a part's role writes in place ([`Part::lie`]).
pub(super) trait Put {
    fn put(&mut self, value: &str);
}

impl Put for String {
    fn put(&mut self, value: &str) {
        value.clone_into(self);
    }
}

impl Put for Vec<u8> {
    fn put(&mut self, value: &str) {
        *self = value.into();
    }
}

impl Put for Holder {
    fn put(&mut self, value: &str) {
        *self = value.as_bytes().into();
    }
}

impl Put for TaskWords {
    fn put(&mut self, value: &str) {
        *self = Self::of(&Line::parse(value));
    }
}

impl Put for Date {
    fn put(&mut self, value: &str) {
        *self = value.parse().expect("a day");
    }
}

impl<T: Put + Default> Put for Option<T> {
    fn put(&mut self, value: &str) {
        self.get_or_insert_with(T::default).put(value);
    }
}

/// The parts of a form whose clause no pass checks, `form`: it is whole.
fn unchecked<'a, T>(_form: T) -> Result<Vec<Part<'a>>, Unchecked> {
    Err(Unchecked)
}

/// Writes `value` in `v`, and gives the lie `lie`.
fn put(v: &mut dyn Put, value: &str, lie: Lie) -> Lie {
    v.put(value);
    lie
}

impl Part<'_> {
    /// Writes the `j`th lie of the part in place and gives its name; none
    /// past the last.
    fn lie(self, j: usize, at: &At<'_, '_>) -> Option<Lie> {
        let first = j == 0;
        match self {
            Self::Name(slot) => {
                let (lie, to) = named(j, slot.shown(), at)?;
                slot.show(to);
                Some(lie)
            }
            Self::Shown(shown) => {
                let (lie, to) = named(j, Some(shown), at)?;
                *shown = to;
                Some(lie)
            }
            Self::File(file) => {
                let source = file.source.pick(Source::Done, Source::Todo);
                let name = source.pick("todo.txt", "done.txt").into();
                let other = errs::File { source, name };
                let zz9 = errs::File {
                    name: "zz9.txt".into(),
                    ..file.clone()
                };
                nth(file, [(Lie::FileName, zz9), (Lie::FileOther, other)], j)
            }
            Self::Sibling(leaf) => leaf.lie(j, at.press),
            Self::Id(lie, v) => first.then(|| put(v, ID, lie)),
            Self::Text(lie, v) => first.then(|| put(v, TEXT, lie)),
            Self::Holder(lie, v) => first.then(|| put(v, HOLDER, lie)),
            Self::Date(lie, v) => first.then(|| put(v, DAY, lie)),
            Self::NotInWords(v) => first.then(|| put(v, ID, Lie::NotInWords)),
            Self::Count(lie, n) => nth(n, [(lie, *n + 1)], j),
            Self::Flag(lie, b) => nth(b, [(lie, !*b)], j),
            Self::Keys(v) => nth(v, KEYS.map(|k| (Lie::HintKeys, k)), j),
            Self::Priority(lie, p) => {
                let other = if *p == Priority::A { b'B' } else { b'A' };
                nth(p, Priority::new(other).map(|p| (lie, p)), j)
            }
            Self::Typed(lie, typed) => {
                first.then(|| typed.lie(at)).flatten().map(|()| lie)
            }
            Self::Value(lie, tag) => {
                let key =
                    Line::parse(tag.as_slice()).tokens().next()?.key.to_vec();
                let date = |t: &TokenView<'_>, tags: &Tags<'_>| {
                    t.is_tag(b"due") && tags.due.is_some()
                        || t.is_tag(b"t") && tags.threshold.is_some()
                };
                let rec = |t: &TokenView<'_>, tags: &Tags<'_>| {
                    t.is_tag(b"rec") && tags.rec.is_some()
                };
                let lies = [
                    Some((lie, [key, b":".into(), TEXT.into()].concat())),
                    held_token(at).map(|t| (Lie::ValueHeld, t)),
                    held_tag(at, date).map(|t| (Lie::ValueDate, t)),
                    held_tag(at, rec).map(|t| (Lie::ValueRec, t)),
                ];
                nth(tag, lies.into_iter().flatten(), j)
            }
        }
    }

    /// How the list shows the task the part names, if it names one.
    fn shown(&self) -> Option<&Shown> {
        match self {
            Self::Name(slot) => slot.shown(),
            Self::Shown(shown) => Some(shown),
            Self::File(_)
            | Self::Id(..)
            | Self::Text(..)
            | Self::Holder(..)
            | Self::Date(..)
            | Self::Count(..)
            | Self::Flag(..)
            | Self::Keys(_)
            | Self::Priority(..)
            | Self::Typed(..)
            | Self::Value(..)
            | Self::Sibling(_)
            | Self::NotInWords(_) => None,
        }
    }
}

impl Slot<'_> {
    /// How the list shows the task, if the clause names one.
    fn shown(&self) -> Option<&Shown> {
        match self {
            Self::One(name) => name.shown.as_ref(),
            Self::Maybe(name) => name.as_ref()?.shown.as_ref(),
        }
    }

    /// Names the task the list shows as `shown`.
    fn show(self, shown: Shown) {
        let name = match self {
            Self::One(name) => name,
            Self::Maybe(name) => name
                .get_or_insert_with(|| errs::Name::on_screen(shown.clone())),
        };
        name.shown = Some(shown);
    }
}

/// The `j`th lie of a task named as `was` names it: by an id no file holds,
/// and by the row nearest it whose task the press does not speak of.
fn named(
    j: usize,
    was: Option<&Shown>,
    at: &At<'_, '_>,
) -> Option<(Lie, Shown)> {
    match j {
        0 => Some((Lie::NameId, Shown::Id(ID.into()))),
        1 => {
            let near = if let Some(Shown::Row(row)) = was {
                *row
            } else {
                0
            };
            let row = other_row(near, at.about, at.press, at.now)?;
            Some((Lie::NameRow, Shown::Row(row)))
        }
        2 => {
            let Some(Shown::Row(row)) = was else {
                return None;
            };
            // mkqx: `at.list` is the list of the clause's first name, not of
            // each name
            let rows = if at.list == List::Before {
                at.press.was
            } else {
                at.now
            };
            let (file, line) = *rows.get(row)?;
            let nr = Nr::from_index(line)?;
            let shown = if file == 0 {
                Shown::Line(nr)
            } else {
                Shown::Done(nr)
            };
            Some((Lie::NameLine, shown))
        }
        _ => None,
    }
}

impl Typed<'_> {
    /// Writes in place what the files hold, if they hold any.
    fn lie(self, at: &At<'_, '_>) -> Option<()> {
        match self {
            Self::Found(typed) => *typed = found(at.press, at.now)?,
            Self::Tag(tag) => *tag = held_token(at)?,
        }
        Some(())
    }
}

/// The first word of the first line the press speaks of.
fn held_token(at: &At<'_, '_>) -> Option<Vec<u8>> {
    let line = Line::parse(at.about.first()?);
    Some(line.tokens().next()?.text.to_vec())
}

/// The first tag of the lines the press speaks of that `kept` reads as
/// kept, by the tags core reads of it alone.
fn held_tag(
    at: &At<'_, '_>,
    kept: impl Fn(&TokenView<'_>, &Tags<'_>) -> bool,
) -> Option<Vec<u8>> {
    let lines = at.about.iter().map(Line::parse);
    lines.into_iter().find_map(|line| {
        let tag = line.tokens().find(|t| {
            let alone = Line::parse(t.text);
            kept(t, &alone.tags())
        })?;
        Some(tag.text.to_vec())
    })
}

impl Leaf<'_> {
    /// Writes the `j`th other variant in place, one the product's own branch
    /// for it excludes, and gives its name.
    fn lie(self, j: usize, press: &Press<'_>) -> Option<Lie> {
        match self {
            Self::Fixed(fixed) => nth(fixed, other_fixed(*fixed).to_vec(), j),
            Self::Back(back) => {
                let others = other_back(back.as_ref());
                nth(back, others.into_iter().map(|(l, b)| (l, Some(b))), j)
            }
            Self::Pass(lie, why) => nth(why, [(lie, other_pass(*why))], j),
            Self::Phrase(how) => nth(how, other_phrase(*how), j),
            Self::Notice(notice) => nth(notice, some(*notice, press), j),
            Self::Waits(how) => {
                nth(how, [(Lie::WaitsHow, other_waits(*how))], j)
            }
            Self::Added(how) => {
                flip(how, Lie::AddedHow, [Added::Added, Added::Named], j)
            }
            Self::Did(did) => {
                nth(did, [(Lie::TasksDidAs, other_did(*did))], j)
            }
            Self::Hidden(show) => {
                let others = [
                    other_hidden(show),
                    Show::new(
                        Before::Esc(usize::from(
                            show.keys() == Before::Esc(0),
                        )),
                        show.gc(),
                        show.switches().to_vec(),
                    ),
                ];
                nth(show, others.map(|other| (Lie::HiddenSwitch, other)), j)
            }
            Self::Verb(verb) => {
                flip(verb, Lie::RunVerb, [Verb::Reopen, Verb::Id], j)
            }
            Self::After(after) => {
                flip(after, Lie::RunAfter, [After::None, After::First], j)
            }
            Self::Words(words) => flip(
                words,
                Lie::HintWords,
                [Words::Help, Words::HelpCommands],
                j,
            ),
            Self::Way(way) => flip(way, Lie::WayAs, [Way::Undo, Way::Redo], j),
        }
    }
}

/// Writes the `j`th of `others` in `at`, and gives its lie; none past the
/// last.
fn nth<T>(
    at: &mut T,
    others: impl IntoIterator<Item = (Lie, T)>,
    j: usize,
) -> Option<Lie> {
    let (lie, other) = others.into_iter().nth(j)?;
    *at = other;
    Some(lie)
}

/// Writes in `at` the other of the pair `a` and `b`, and gives the lie
/// `lie`; none past the first.
fn flip<T: Copy + PartialEq>(
    at: &mut T,
    lie: Lie,
    [a, b]: [T; 2],
    j: usize,
) -> Option<Lie> {
    let other = if *at == a { b } else { a };
    nth(at, [(lie, other)], j)
}

/// The lies of the fixed words `fixed`, each said as other words the
/// product's own branch for them excludes.
const fn other_fixed(fixed: Fixed) -> &'static [(Lie, Fixed)] {
    match fixed {
        Fixed::Deleted => &[(Lie::DeletedAsStopped, Fixed::Stopped)],
        // and as a start ([`of_sibling`])
        Fixed::Stopped => &[(Lie::StoppedAsDeleted, Fixed::Deleted)],
        Fixed::IsDone => &[
            (Lie::IsDoneAsIsArchived, Fixed::IsArchived),
            (Lie::IsDoneAsAlreadyThere, Fixed::AlreadyThere),
            (Lie::IsDoneAsStampByText, Fixed::StampByText),
            (Lie::IsDoneAsWouldBeEmpty, Fixed::WouldBeEmpty),
        ],
        Fixed::IsArchived => &[(Lie::IsArchivedAsIsDone, Fixed::IsDone)],
        Fixed::AlreadyThere => {
            &[(Lie::AlreadyThereAsAlreadyAtTop, Fixed::AlreadyAtTop)]
        }
        Fixed::StampByText => &[(Lie::StampByTextAsIsDone, Fixed::IsDone)],
        Fixed::WouldBeEmpty => &[(Lie::WouldBeEmptyAsIsDone, Fixed::IsDone)],
        Fixed::SeriesEnded => &[(Lie::SeriesEndedAsBadRec, Fixed::BadRec)],
        Fixed::BadRec => &[(Lie::BadRecAsSeriesEnded, Fixed::SeriesEnded)],
        Fixed::Deprioritized => {
            &[(Lie::DeprioritizedAsNoPriority, Fixed::NoPriority)]
        }
        // said by no seed, or of no kind a pass checks
        Fixed::NoPriority
        | Fixed::DueCleared
        | Fixed::NoDueDate
        | Fixed::Unchanged
        | Fixed::EditedMeanwhile
        | Fixed::ClaimByText
        | Fixed::IdNeverChanged
        | Fixed::AlreadyAtTop
        | Fixed::AlreadyAtEnd
        | Fixed::NothingChanged
        | Fixed::AlreadyOpen
        | Fixed::NotArchived
        | Fixed::NotStarted
        | Fixed::AlreadyGone
        | Fixed::NoLongerMatches
        | Fixed::NothingToArchive
        | Fixed::NoDuplicates
        | Fixed::NoSuchTask
        | Fixed::ListChanged
        | Fixed::TargetAndAnchor
        | Fixed::TwoPriorities
        | Fixed::PriorityByTag
        | Fixed::NewTaskWaits
        | Fixed::EmptyTask => &[],
    }
}

/// The lies of a task reopened and given back as `back` says (none: kept by
/// no one), each to a holder of no claim, and yours again said now yours
/// and back.
fn other_back(back: Option<&Back>) -> Vec<(Lie, Back)> {
    let to = || Back::To(HOLDER.into());
    match back {
        None => vec![(Lie::NoBackAsTo, to())],
        Some(Back::YoursAgain) => vec![
            (Lie::YoursAgainAsTo, to()),
            (Lie::YoursSwapped, Back::NowYours),
        ],
        Some(Back::NowYours) => vec![
            (Lie::YoursAgainAsTo, to()),
            (Lie::YoursSwapped, Back::YoursAgain),
        ],
        // its holder is lied ([`Part::Holder`])
        Some(Back::To(_)) => Vec::new(),
    }
}

/// How a claim is said (`how`), said as another; one taken over no key
/// says.
const fn other_phrase(how: Phrase) -> Option<(Lie, Phrase)> {
    match how {
        Phrase::Is => Some((Lie::ClaimIsAsWas, Phrase::Was)),
        Phrase::Was => Some((Lie::ClaimWasAsTakenOver, Phrase::TakenOver)),
        Phrase::TakenOver => None,
    }
}

/// How a task waits (`how`), said the other way: waits now and already,
/// waits no longer and does not.
const fn other_waits(how: Waits) -> Waits {
    match how {
        Waits::Now => Waits::Already,
        Waits::Does | Waits::Already => Waits::Now,
        Waits::NoLonger => Waits::DoesNot,
        Waits::DoesNot => Waits::NoLonger,
    }
}

/// Why a key passes a task over, said as another reason that the product's
/// own branch for it excludes (`ops/pass.rs`).
const fn other_pass(why: Pass) -> Pass {
    match why {
        Pass::AlreadyDone => Pass::AlreadyWontdo,
        Pass::AlreadyWontdo | Pass::Archived | Pass::AlreadyDue => {
            Pass::AlreadyDone
        }
        Pass::Underway => Pass::NotUnderway,
        Pass::NotUnderway => Pass::Underway,
    }
}

/// What a key did to tasks, said as another thing a command does (the
/// command's own did, `actions.rs` `shortened`).
const fn other_did(did: Did) -> Did {
    match did {
        Did::Done => Did::WontDo,
        Did::WontDo | Did::DueToday => Did::Done,
        Did::Started => Did::Stopped,
        Did::Stopped => Did::Started,
    }
}

/// Switches said hidden other than those of `show`: one more that is not
/// said, or one fewer when all are (`view.rs`).
fn other_hidden(show: &Show) -> Show {
    let mut switches = show.switches().to_vec();
    let unsaid = TOGGLES.into_iter().find(|w| !switches.contains(w));
    match unsaid {
        Some(what) => switches.push(what),
        None => _ = switches.pop(),
    }
    Show::new(show.keys(), show.gc(), switches)
}

/// The notice `notice` that some line the key is over is done (`SomeDone`)
/// or archived, said of the other: none where the key is over a line of the
/// file the other names (it is true too).
fn some(notice: Notice, press: &Press<'_>) -> Option<(Lie, Notice)> {
    let archived = notice == Notice::SomeDone;
    if press.over.iter().any(|at| (at.0 == 1) == archived) {
        return None;
    }
    Some(if archived {
        (Lie::SomeDoneAsSomeArchived, Notice::SomeArchived)
    } else {
        (Lie::SomeArchivedAsSomeDone, Notice::SomeDone)
    })
}

/// The dependents of the first id said gone for changed, or the other way.
fn unrestored_sibling(all: &[Losses]) -> Option<(Lie, Vec<Losses>)> {
    let (first, rest) = all.split_first()?;
    let (lie, [gone, lost]) = match (first.gone, first.lost) {
        (0, 0) => (Lie::UnrestoredAsDependentGone, [1, 0]),
        (0, lost) => (Lie::DependentChangedAsGone, [lost, 0]),
        (gone, lost) => (Lie::DependentGoneAsChanged, [0, gone + lost]),
    };
    let first = Losses {
        id: first.id.clone(),
        gone,
        lost,
        changed: Vec::new(),
    };
    Some((lie, [&[first], rest].concat()))
}

/// The lie of the clause `c` said at `press` as another form, with its
/// fields, that the product's own branch for it excludes.
fn siblings(c: &C, press: &Press<'_>) -> Option<(Lie, C)> {
    match c {
        C::Of(name, of) => {
            let (lie, of) = of_sibling(of)?;
            Some((lie, C::Of(name.clone(), of)))
        }
        // relinked when the `dep:` names another id, else unblocked
        // (`relink.rs`)
        C::Relinked(n) => {
            Some((Lie::RelinkedAsUnblocked, C::Unblocked(n.clone())))
        }
        C::Unblocked(n) => {
            Some((Lie::UnblockedAsRelinked, C::Relinked(n.clone())))
        }
        C::Cycle(p, there) => Some((Lie::CycleCut, C::Cycle(cut(p), *there))),
        C::Unrestored(all) => {
            let (lie, all) = unrestored_sibling(all)?;
            Some((lie, C::Unrestored(all)))
        }
        // changed when a line is not as read, else moved (`prompt.rs`
        // `counted`)
        C::Count(Count::Tasks(n, Tasks::Moved)) => Some((
            Lie::TasksMovedAsChanged,
            C::Count(Count::Tasks(*n, Tasks::Changed(true))),
        )),
        C::Screen(s) => {
            let (lie, s) = shut_sibling(s, press)?;
            Some((lie, C::Screen(s)))
        }
        C::Moved { .. }
        | C::Archived(..)
        | C::FinishedMove(..)
        | C::Followed(..)
        | C::Blocked(..)
        | C::Mismatch(..)
        | C::Twins(..)
        | C::IdTaken(..)
        | C::IdInBoth(..)
        | C::IdOnLinesOf(..)
        | C::IdLeftIn(..)
        | C::Count(..)
        | C::NothingReady(_)
        | C::Said(_)
        | C::Hint(..)
        | C::Tail(..)
        | C::Way(..)
        | C::TakesNoTasks(_)
        | C::NoTask(_)
        | C::Fail(_)
        | C::Logged(_)
        | C::Command(_) => None,
        C::Pending(..) | C::Stopped(..) => {
            panic!("no press stops a write: {c:?}")
        }
    }
}

/// `actions.rs` `refuse` on one closed task, `screen`: done of a line of
/// todo.txt, archived of one of done.txt, and of a dependent's, whether it
/// has an id lsty may write; said of a line it is false of.
fn shut_sibling(screen: &Screen, press: &Press<'_>) -> Option<(Lie, Screen)> {
    Some(match screen {
        Screen::Closed(at, reach) => {
            let archived = Screen::Archived(at.clone(), reach.clone());
            (Lie::ClosedAsArchived, archived)
        }
        Screen::Archived(at, reach) if shut_held(Shut::IdFindsNone, press) => {
            (Lie::ArchivedAsNoId, Screen::NoId(at.clone(), reach.clone()))
        }
        Screen::Archived(at, reach) if !shut_held(Shut::NoId, press) => (
            Lie::ArchivedAsIdFindsNone,
            Screen::IdFindsNone(at.clone(), reach.clone()),
        ),
        Screen::NoId(at, reach) => (
            Lie::NoIdAsIdFindsNone,
            Screen::IdFindsNone(at.clone(), reach.clone()),
        ),
        Screen::IdFindsNone(at, reach) => (
            Lie::IdFindsNoneAsNoId,
            Screen::NoId(at.clone(), reach.clone()),
        ),
        Screen::Archived(..)
        | Screen::AllDone(_)
        | Screen::Notice(_)
        | Screen::Busy(_)
        | Screen::Emptied(..)
        | Screen::Sorted(..)
        | Screen::Opened(_)
        | Screen::Set(..)
        | Screen::Hidden(_)
        | Screen::Shows(..)
        | Screen::NewId(..)
        | Screen::RenewId(..)
        | Screen::Theme(..)
        | Screen::Sticky
        | Screen::Links(_)
        | Screen::Failed(..)
        | Screen::Warning(..)
        | Screen::Filter(_)
        | Screen::Value(_) => return None,
    })
}

/// What a clause says of its task, `of`, said as another form with its
/// fields.
fn of_sibling(of: &O) -> Option<(Lie, O)> {
    Some(match of {
        O::Fixed(Fixed::Stopped) => (Lie::StoppedAsStarted, O::Started(None)),
        O::Started(None) => (Lie::StartedAsStopped, O::Fixed(Fixed::Stopped)),
        O::HasNo(t) => (Lie::HasNoAsUntagged, O::Untagged(t.clone())),
        // not valid when one is a `rec:` (`typed.rs` `soft_tags`)
        O::NotDates(bad) => {
            (Lie::NotDatesAsNotValid, O::NotValid(bad.clone()))
        }
        O::NotValid(bad) => {
            (Lie::NotValidAsNotDates, O::NotDates(bad.clone()))
        }
        O::Prioritized(p) => (Lie::PrioritizedAsHas, O::HasPriority(*p)),
        O::Reprioritized(from, to) => {
            (Lie::ReprioritizedSwapped, O::Reprioritized(*to, *from))
        }
        O::Reopened(..) => (Lie::ReopenedAsIsDone, O::Fixed(Fixed::IsDone)),
        O::Fixed(_)
        | O::Started(Some(_))
        | O::StartedBy(..)
        | O::Resumed(_)
        | O::StartsOn(_)
        | O::Done(..)
        | O::Due(_)
        | O::Waits(..)
        | O::Stopped(..)
        | O::BlockedBy(..)
        | O::Line(_)
        | O::HasNoTerm(_)
        | O::Untagged(_)
        | O::Tagged(_)
        | O::AlreadyHas(_)
        | O::Reset(..)
        | O::FirstCounts(_)
        | O::IsId(..)
        | O::IsNowId(..)
        | O::AlreadyHasId(_)
        | O::AlreadyIn(_)
        | O::Pass(..)
        | O::HasPriority(_)
        | O::Added(..)
        | O::NextAdded(..)
        | O::Claim(..) => return None,
    })
}

/// The path `path`, which ends at its first task again, with its last step
/// before it left out: no longer a loop.
fn cut(path: &[errs::Name]) -> Vec<errs::Name> {
    let mut path = path.to_vec();
    path.remove(path.len() - 2);
    path
}

/// Text that finds a task, said to find none: a held id, else a row of
/// `now`.
fn found(press: &Press<'_>, now: &Rows) -> Option<String> {
    let id = held(press.files[1]).first().map(|id| format!("id:{id}"));
    id.or_else(|| now.keys().min().map(ToString::to_string))
}

/// The ids the lines of `files` hold, in order.
fn held(files: &Files) -> Vec<String> {
    let lines = files.iter().flat_map(|f| f.split(|b| *b == b'\n'));
    let ids = lines.filter_map(|l| {
        let line = Line::parse(l);
        line.tags().id.map(errs::lossy)
    });
    ids.collect()
}

/// The lines the message `truth` and `press` speak of: those of each task
/// a clause names, before the key and after (a twin with the same words is
/// the same task), and those the key acted on.
fn spoken_of<'a>(
    truth: &[errs::Msg],
    press: &Press<'a>,
    now: &Rows,
) -> Vec<&'a [u8]> {
    let mut lines = Vec::new();
    for c in truth.iter().flat_map(errs::Msg::clauses) {
        let mut c = c.clone();
        let shown: Vec<Shown> = if let Ok(parts) = parts(&mut c) {
            parts.iter().filter_map(Part::shown).cloned().collect()
        } else {
            let names = c.names_mut().into_iter();
            names.filter_map(|n| n.shown.clone()).collect()
        };
        lines.extend(shown.iter().flat_map(|s| lines_of(s, press, now)));
    }
    let acted = press
        .seen
        .iter()
        .filter_map(|&at| line_at(press.files[0], at));
    lines.extend(acted);
    lines
}

/// The lines of the task `shown` names, before the key and after.
fn lines_of<'a>(
    shown: &Shown,
    press: &Press<'a>,
    now: &Rows,
) -> Vec<&'a [u8]> {
    let in_files = |at| press.files.map(|f| line_at(f, at)).into_iter();
    match shown {
        Shown::Row(row) => row_lines(*row, press, now).collect(),
        Shown::Line(nr) => in_files((0, nr.index())).flatten().collect(),
        Shown::Done(nr) => in_files((1, nr.index())).flatten().collect(),
        Shown::Id(id) => {
            let files = press.files.into_iter().flatten();
            let lines = files.flat_map(|f| f.split(|b| *b == b'\n'));
            lines.filter(|l| has_id(l, id)).collect()
        }
        // names no task (`said.rs` `Name::shown`)
        Shown::Words(_) | Shown::Typed(_) => Vec::new(),
    }
}

/// The lines of the row `row` of the list before the key (`was`, of the
/// files it read) and after it (`press.files`).
fn row_lines<'a>(
    row: usize,
    press: &Press<'a>,
    now: &Rows,
) -> impl Iterator<Item = &'a [u8]> {
    let before = press
        .was
        .get(&row)
        .and_then(|&at| line_at(press.listed, at));
    let after = now.get(&row).and_then(|&at| line_at(press.files[1], at));
    [before, after].into_iter().flatten()
}

/// The row of the list after the key nearest `near` whose line, before the
/// key or after, is none of the lines `about` and holds none of their ids.
pub(super) fn other_row(
    near: usize,
    about: &[&[u8]],
    press: &Press<'_>,
    now: &Rows,
) -> Option<usize> {
    let id = |l: &[u8]| Line::parse(l).tags().id.map(<[u8]>::to_vec);
    let ids: Vec<_> = about.iter().filter_map(|l| id(l)).collect();
    let spoken = |l: &[u8]| {
        about.contains(&l) || id(l).is_some_and(|i| ids.contains(&i))
    };
    let mut rows: Vec<_> = now.keys().copied().collect();
    rows.sort_unstable_by_key(|&r| (r.abs_diff(near), r));
    rows.into_iter()
        .find(|&row| !row_lines(row, press, now).any(spoken))
}

//! The parts of a clause: each field of each form, bound by its name and
//! given back by its role, whose lie the role makes ([`Part::lie`]); or the
//! whole form handed to [`unchecked`], for a clause no pass checks.

use lsty_core::{
    errs::{
        Added, After, Back, Before, Blocker, ById, Clause as C, Count, Did,
        File, First, Fixed, Given, Hint, Name, Notice, Of as O, Pass, Phrase,
        Reach, Screen, Show, Shown, TaskWords, Tasks, Token, Verb, Waits, Way,
        Words,
    },
    priority::Priority,
    todotxt::Holder,
};

use super::{super::said::aimed, Lie, Put, unchecked};

/// A part of a clause, by its role; one that carries a [`Lie`] is named by
/// the form it is of.
pub(super) enum Part<'a> {
    /// A task the clause names.
    Name(Slot<'a>),
    /// A task the screen words name, as the list shows it.
    Shown(&'a mut Shown),
    /// A file of the list, by its name.
    File(&'a mut File),
    /// An id.
    Id(Lie, &'a mut dyn Put),
    /// Words: of a line, a tag, a blocker, a command typed.
    Text(Lie, &'a mut dyn Put),
    /// Who holds a claim.
    Holder(Lie, &'a mut dyn Put),
    /// A day.
    Date(Lie, &'a mut dyn Put),
    /// A number.
    Count(Lie, &'a mut usize),
    /// Whether the words say one thing or the other.
    Flag(Lie, &'a mut bool),
    /// The keys a command or a key comes after.
    Keys(&'a mut Before),
    /// A priority.
    Priority(Lie, &'a mut Priority),
    /// What the files are said not to hold.
    Typed(Lie, Typed<'a>),
    /// A tag the line is said to hold as typed.
    Value(Lie, &'a mut Vec<u8>),
    /// A variant with no field, said as another.
    Sibling(Leaf<'a>),
    /// A part the words leave out.
    NotInWords(&'a mut Vec<u8>),
}

/// Where a clause names a task.
pub(super) enum Slot<'a> {
    One(&'a mut Name),
    /// A task a clause may name, or not.
    Maybe(&'a mut Option<Name>),
}

/// What a clause says the files do not hold.
pub(super) enum Typed<'a> {
    /// Text typed that found no task.
    Found(&'a mut String),
    /// A tag a task has not.
    Tag(&'a mut Vec<u8>),
}

/// A variant with no field, each of its enum.
pub(super) enum Leaf<'a> {
    Fixed(&'a mut Fixed),
    Pass(Lie, &'a mut Pass),
    Waits(&'a mut Waits),
    Phrase(&'a mut Phrase),
    Back(&'a mut Option<Back>),
    Added(&'a mut Added),
    Did(&'a mut Did),
    Hidden(&'a mut Show),
    /// `SomeDone` or `SomeArchived`.
    Notice(&'a mut Notice),
    Verb(&'a mut Verb),
    After(&'a mut After),
    Words(&'a mut Words),
    Way(&'a mut Way),
}

/// A form whose clause no pass checks.
pub(super) struct Unchecked;

/// The parts of the clause `c`.
#[expect(clippy::too_many_lines, reason = "every clause is listed")]
pub(super) fn parts(c: &mut C) -> Result<Vec<Part<'_>>, Unchecked> {
    Ok(match c {
        C::Of(name, of) => {
            let mut parts = of_task(of)?;
            parts.push(Part::Name(Slot::One(name)));
            parts
        }
        C::Moved {
            first,
            second,
            back,
        } => moved(first, second, back),
        C::Archived(f, at) => vec![Part::File(f), Part::Name(Slot::Maybe(at))],
        C::FinishedMove(at, id) => {
            vec![Part::Name(Slot::One(at)), Part::NotInWords(id)]
        }
        C::Relinked(names) | C::ChangedSince(names) | C::Unblocked(names) => {
            named(names, [])
        }
        C::Cycle(p, there) => named(p, [Part::Flag(Lie::CycleThere, there)]),
        C::Followed(names, id) => {
            named(names, [Part::Id(Lie::FollowedId, id)])
        }
        C::Blocked(name, by, cycle) => blocked(Some(name), by, cycle),
        C::Twins(id, lines, also) => {
            let id = Part::Id(Lie::TwinsId, id);
            let lines = Part::Count(Lie::TwinsCount, lines);
            named(also, [id, lines])
        }
        C::IdInBoth(id, todo, done) => vec![
            Part::Id(Lie::InBothId, id),
            Part::File(todo),
            Part::File(done),
        ],
        C::IdOnLinesOf(id, lines, file) => vec![
            Part::Id(Lie::IdOnLinesOfId, id),
            Part::Count(Lie::IdOnLinesOfCount, lines),
            Part::File(file),
        ],
        C::Unrestored(id) => vec![Part::Id(Lie::UnrestoredId, id)],
        C::DependentChanged(id, n) => dependents(id, n, CHANGED),
        C::DependentGone(id, n) => dependents(id, n, GONE),
        C::Count(count) => counted(count)?,
        C::Said(fixed) => vec![Part::Sibling(Leaf::Fixed(fixed))],
        C::Hint(keys, hint) | C::Tail(keys, hint) => keyed(keys, hint)?,
        C::Way(way, done) => vec![
            Part::Sibling(Leaf::Way(way)),
            Part::Flag(Lie::WayCant, done),
        ],
        C::Screen(screen) => on_screen(screen)?,
        C::TakesNoTasks(command) => {
            vec![Part::Text(Lie::TakesNoTasksCommand, command)]
        }
        C::NoTask(typed) => {
            vec![Part::Typed(Lie::NoTaskHeld, Typed::Found(typed))]
        }
        C::Mismatch(name, got, want) => return unchecked((name, got, want)),
        C::IdTaken(id, by) => {
            vec![Part::Id(Lie::IdTakenId, id), Part::Name(Slot::One(by))]
        }
        C::IdLeftIn(id, lines, file) => return unchecked((id, lines, file)),
        C::NothingReady(skips) => return unchecked(skips),
        C::Fail(fail) => return unchecked(fail),
        C::Logged(text) | C::Command(text) => return unchecked(text),
        C::Pending(files, how) => panic!("a write stopped: {files:?} {how:?}"),
        C::Stopped(w, l) => panic!("a write stopped: {w:?} {l:?}"),
    })
}

/// The lies of the id and of the count of dependents changed since.
const CHANGED: [Lie; 2] =
    [Lie::DependentChangedId, Lie::DependentChangedCount];

/// The lies of the id and of the count of dependents gone.
const GONE: [Lie; 2] = [Lie::DependentGoneId, Lie::DependentGoneCount];

/// The parts of what a paste says of `n` dependents of `id`.
fn dependents<'a>(
    id: &'a mut String,
    n: &'a mut usize,
    [of_id, of_count]: [Lie; 2],
) -> Vec<Part<'a>> {
    vec![Part::Id(of_id, id), Part::Count(of_count, n)]
}

/// The parts of what a clause says of its task, `of`.
#[expect(clippy::too_many_lines, reason = "every form is listed")]
fn of_task(of: &mut O) -> Result<Vec<Part<'_>>, Unchecked> {
    Ok(match of {
        O::Fixed(fixed) => vec![Part::Sibling(Leaf::Fixed(fixed))],
        O::Started(by) => vec![Part::Holder(Lie::StartedAsStartedBy, by)],
        O::StartedBy(by, text) => vec![
            Part::Holder(Lie::StartedByHolder, by),
            Part::Text(Lie::StartedByText, text),
        ],
        O::Resumed(text) => vec![Part::Text(Lie::ResumedText, text)],
        O::Done(wontdo, text) => vec![
            Part::Flag(Lie::DoneAsWontDo, wontdo),
            Part::Text(Lie::DoneText, text),
        ],
        O::Due(day) => vec![Part::Date(Lie::DueDate, day)],
        O::Waits(how, names, by) => {
            let by = by.as_mut().map(Part::NotInWords);
            let how = Part::Sibling(Leaf::Waits(how));
            named(names, [how].into_iter().chain(by))
        }
        O::Stopped(names, holder) => {
            named(names, [Part::Holder(Lie::StoppedHolder, holder)])
        }
        O::BlockedBy(by, cycle) => blocked(None, by, cycle),
        O::Line(line) => vec![Part::Text(Lie::LineText, line)],
        O::HasNo(tag) => vec![Part::Typed(Lie::HasNoTag, Typed::Tag(tag))],
        O::Untagged(tag) => vec![Part::Text(Lie::UntaggedTag, tag)],
        O::Tagged(tag) => token(tag, Lie::TaggedTag, []),
        O::AlreadyHas(tag) => token(tag, Lie::AlreadyHasTag, []),
        O::Reset(was, tag) => {
            token(tag, Lie::ResetTag, [Part::Text(Lie::ResetWas, was)])
        }
        O::NotDates(bad) => values(bad, Lie::NotDatesToken),
        O::NotValid(bad) => values(bad, Lie::NotValidToken),
        O::FirstCounts(firsts) => firsts.iter_mut().flat_map(first).collect(),
        O::IsId(id, kept) => vec![
            Part::Id(Lie::IsIdId, id),
            Part::Flag(Lie::IsIdUnchanged, kept),
        ],
        O::IsNowId(id, was) => {
            vec![Part::Id(Lie::IsNowIdId, id), Part::Id(Lie::IsNowIdWas, was)]
        }
        O::AlreadyHasId(id) => vec![Part::Id(Lie::AlreadyHasIdId, id)],
        O::Reopened(at, back) => reopened(at, back),
        O::Pass(why, due) => vec![
            Part::Sibling(Leaf::Pass(Lie::PassReason, why)),
            Part::Date(Lie::PassDue, due),
        ],
        O::Prioritized(p) => vec![Part::Priority(Lie::PrioritizedPriority, p)],
        O::Reprioritized(from, to) => vec![
            Part::Priority(Lie::ReprioritizedFrom, from),
            Part::Priority(Lie::ReprioritizedTo, to),
        ],
        O::HasPriority(p) => vec![Part::Priority(Lie::HasPriorityPriority, p)],
        O::Added(how @ (Added::Added | Added::Named), id, text) => {
            added(how, id, text)
        }
        O::NextAdded(next, why) => vec![
            Part::Text(Lie::NextAddedText, next),
            Part::Date(Lie::NextAddedDue, why),
        ],
        O::Claim(how, holder, yours, since) => {
            claimed(how, holder, yours, since)
        }
        O::StartsOn(day) => return unchecked(day),
        O::HasNoTerm(term) => return unchecked(term),
        O::AlreadyIn(file) => return unchecked(file),
        O::Added(Added::Found, id, text) => return unchecked((id, text)),
    })
}

/// The parts of the count `count`.
fn counted(count: &mut Count) -> Result<Vec<Part<'_>>, Unchecked> {
    Ok(match count {
        Count::Tasks(n, tasks) => {
            let mut parts = of_tasks(tasks)?;
            parts.push(Part::Count(Lie::TasksCount, n));
            parts
        }
        // the reader refuses a paste that cannot be (`said/words.rs`), and
        // the words leave the third number out but of a join
        Count::Pasted(tasks, moved, joined) => vec![
            Part::Count(Lie::PastedFirst, tasks),
            Part::Count(Lie::PastedSecond, moved),
            Part::Count(Lie::PastedThird, joined),
        ],
        Count::Yanked(n) => vec![Part::Count(Lie::YankedCount, n)],
        Count::Dropped => vec![],
        Count::Archived(n, file) => return unchecked((n, file)),
        Count::Blanks(n) | Count::Duplicates(n) | Count::Stale(n) => {
            return unchecked(n);
        }
    })
}

/// The parts of what the tasks counted were, `tasks`.
fn of_tasks(tasks: &mut Tasks) -> Result<Vec<Part<'_>>, Unchecked> {
    Ok(match tasks {
        Tasks::Did(did) => vec![Part::Sibling(Leaf::Did(did))],
        Tasks::Passed(why) => {
            vec![Part::Sibling(Leaf::Pass(Lie::TasksPassedAs, why))]
        }
        Tasks::Changed(changed) => {
            vec![Part::Flag(Lie::TasksChangedAs, changed)]
        }
        // said as changed ([`super::siblings`])
        Tasks::Moved => Vec::new(),
        Tasks::NotDone | Tasks::AlreadyArchived => return unchecked(()),
    })
}

/// The parts of the hint `hint`.
fn hinted(hint: &mut Hint) -> Result<Vec<Part<'_>>, Unchecked> {
    Ok(match hint {
        Hint::Run(call) => {
            let (verb, names, after) = call.parts_mut();
            let verb = Part::Sibling(Leaf::Verb(verb));
            named(names, [verb, run_after(after)])
        }
        Hint::Undep(task, on) => named(on, [Part::Name(Slot::One(task))]),
        Hint::Blocked(or) => match or {
            Some(or) => hinted(or)?,
            None => Vec::new(),
        },
        Hint::StartFirst(call) => named(call.parts_mut().1, []),
        Hint::NewId(at, expect) | Hint::RenewId(at, expect) => vec![
            Part::Name(Slot::One(at)),
            Part::Text(Lie::HintExpect, &mut expect.0),
        ],
        Hint::ById(by) => by_id(by),
        Hint::PriorityFirst(p) => {
            vec![Part::Priority(Lie::PriorityFirstPriority, p)]
        }
        Hint::Words(words) => vec![Part::Sibling(Leaf::Words(words))],
        Hint::KeptIn(path) => vec![Part::Text(Lie::KeptInPath, path)],
        Hint::NowOn(id, names) => named(names, [Part::Id(Lie::NowOnId, id)]),
        Hint::Usage(synopsis) => return unchecked(synopsis),
    })
}

/// The part of what a hint's command adds after its tasks, `after`.
fn run_after(after: &mut After) -> Part<'_> {
    match after {
        After::Priority(p) => Part::Priority(Lie::RunPriority, p),
        what @ (After::None | After::First | After::IgnoreBlocked) => {
            Part::Sibling(Leaf::After(what))
        }
    }
}

/// The parts of a hint that names tasks by id, `by`.
fn by_id(by: &mut ById) -> Vec<Part<'_>> {
    match by {
        ById::Use(verb, handle, text, given) => {
            let none = Given::default();
            assert!(*given == none, "a key gives no option: {given:?}");
            vec![
                Part::Sibling(Leaf::Verb(verb)),
                Part::Text(Lie::ByIdText, handle),
                Part::Text(Lie::ByIdText, &mut text.0),
            ]
        }
        ById::Call(id, command, rest) => {
            let id = Part::Id(Lie::ByIdId, id);
            let command = Part::Text(Lie::ByIdText, command);
            let rest = rest.iter_mut().map(|w| Part::Text(Lie::ByIdText, w));
            rest.chain([id, command]).collect()
        }
        ById::Each(each) => (each.iter_mut())
            .flat_map(|(id, handle)| {
                [Part::Id(Lie::ByIdId, id), Part::Text(Lie::ByIdText, handle)]
            })
            .collect(),
    }
}

/// The parts of a hint, and the keys before it when it names what to press.
fn keyed<'a>(
    keys: &'a mut Before,
    hint: &'a mut Hint,
) -> Result<Vec<Part<'a>>, Unchecked> {
    let command = aimed(hint, false).is_some();
    let mut parts = hinted(hint)?;
    parts.extend(command.then_some(Part::Keys(keys)));
    Ok(parts)
}

/// The keys before the step of a key, when one is said.
const fn reached(reach: &mut Reach) -> Option<&mut Before> {
    match reach {
        #[expect(unused_variables, reason = "held with the keys, as one")]
        Reach::Rows(keys, rows) => Some(keys),
        Reach::Key(keys) => Some(keys),
        Reach::Away => None,
    }
}

/// The parts of the screen words `screen`.
fn on_screen(screen: &mut Screen) -> Result<Vec<Part<'_>>, Unchecked> {
    Ok(match screen {
        Screen::Archived(at, reach)
        | Screen::Closed(at, reach)
        | Screen::NoId(at, reach)
        | Screen::IdFindsNone(at, reach) => {
            let keys = reached(reach).map(Part::Keys);
            [Part::Shown(at)].into_iter().chain(keys).collect()
        }
        Screen::NewId(at, keys) | Screen::RenewId(at, keys) => {
            vec![Part::Shown(at), Part::Keys(keys)]
        }
        Screen::AllDone(reach) => {
            reached(reach).map(Part::Keys).into_iter().collect()
        }
        Screen::Shows(show, at) => {
            vec![Part::Shown(at), Part::Sibling(Leaf::Hidden(show))]
        }
        Screen::Notice(some @ (Notice::SomeDone | Notice::SomeArchived)) => {
            vec![Part::Sibling(Leaf::Notice(some))]
        }
        // each lied as said over no rows ([`super::over_nothing`])
        Screen::Notice(Notice::DueToday | Notice::NoLink) => Vec::new(),
        #[expect(unused_variables, reason = "the reader passes over it")]
        Screen::Hidden(show) => Vec::new(),
        Screen::Notice(
            notice @ (Notice::Refused
            | Notice::DepRefused
            | Notice::Gone
            | Notice::PutBack
            | Notice::NoLastVisual
            | Notice::VisualNotShown
            | Notice::NoJumpBack
            | Notice::NoUndo
            | Notice::NoRedo
            | Notice::NoFilters
            | Notice::FiltersCleared
            | Notice::Unreadable
            | Notice::Discarded
            | Notice::Alike
            | Notice::NoTags
            | Notice::NoBox
            | Notice::CopiedInstead
            | Notice::Cycle
            | Notice::NoPrerequisite
            | Notice::NothingMatches
            | Notice::TooSmall),
        ) => return unchecked(notice),
        Screen::Busy(text)
        | Screen::Opened(text)
        | Screen::Filter(text)
        | Screen::Value(text) => return unchecked(text),
        Screen::Sorted(field, keys) => return unchecked((field, keys)),
        Screen::Emptied(at, reach) => return unchecked((at, reach)),
        Screen::Set(key, value) | Screen::Theme(key, value) => {
            return unchecked((key, value));
        }
        Screen::Links(n) => return unchecked(n),
        Screen::Failed(failed, fail) => return unchecked((failed, fail)),
        Screen::Warning(set, msg, at) => return unchecked((set, msg, at)),
        Screen::Sticky => return unchecked(()),
    })
}

/// A part for each task `names` names, and then the parts `and`.
fn named<'a>(
    names: &'a mut [Name],
    and: impl IntoIterator<Item = Part<'a>>,
) -> Vec<Part<'a>> {
    let names = names.iter_mut().map(|name| Part::Name(Slot::One(name)));
    names.chain(and).collect()
}

/// A part for each of the tags `tags`, each of the lie `lie`.
fn values(tags: &mut [Vec<u8>], lie: Lie) -> Vec<Part<'_>> {
    tags.iter_mut().map(|w| Part::Value(lie, w)).collect()
}

/// The parts of a move of `first`, and of `second` after it, before it if
/// `back`.
fn moved<'a>(
    first: &'a mut Name,
    second: &'a mut Option<Name>,
    back: &'a mut bool,
) -> Vec<Part<'a>> {
    let lie = [Lie::MovedAsBack, Lie::MovedBackAsTo][usize::from(*back)];
    let first = Part::Name(Slot::One(first));
    vec![
        first,
        Part::Name(Slot::Maybe(second)),
        Part::Flag(lie, back),
    ]
}

/// The parts of a task blocked, `name` if the clause names it, by the
/// blockers `by`, a cycle if `cycle`.
fn blocked<'a>(
    name: Option<&'a mut Name>,
    by: &'a mut [Blocker],
    cycle: &'a mut bool,
) -> Vec<Part<'a>> {
    let by = by.iter_mut().flat_map(|Blocker(name, text)| {
        [
            Part::Name(Slot::One(name)),
            Part::Text(Lie::BlockerText, text),
        ]
    });
    let name = name.map(|name| Part::Name(Slot::One(name)));
    let cycle = Part::Flag(Lie::BlockedCycle, cycle);
    by.chain(name).chain([cycle]).collect()
}

/// The parts of a task reopened, `at` if the clause names it, given back as
/// `back` says.
fn reopened<'a>(
    at: &'a mut Option<Name>,
    back: &'a mut Option<Back>,
) -> Vec<Part<'a>> {
    let back = match back {
        Some(Back::To(holder)) => Part::Holder(Lie::BackHolder, holder),
        back @ (Some(Back::YoursAgain | Back::NowYours) | None) => {
            Part::Sibling(Leaf::Back(back))
        }
    };
    vec![Part::Name(Slot::Maybe(at)), back]
}

/// The parts of a task added, as `how` says, with the id `id` and the words
/// `text`.
fn added<'a>(
    how: &'a mut Added,
    id: &'a mut Option<String>,
    text: &'a mut TaskWords,
) -> Vec<Part<'a>> {
    vec![
        Part::Sibling(Leaf::Added(how)),
        Part::Id(Lie::AddedId, id),
        Part::Text(Lie::AddedText, text),
    ]
}

/// The parts of a claim said as `how`, by `holder`, yours if `yours`, held
/// since `since`.
fn claimed<'a>(
    how: &'a mut Phrase,
    holder: &'a mut Holder,
    yours: &'a mut bool,
    since: &'a mut Option<String>,
) -> Vec<Part<'a>> {
    vec![
        Part::Sibling(Leaf::Phrase(how)),
        Part::Holder(Lie::ClaimHolder, holder),
        Part::Flag(Lie::ClaimYours, yours),
        Part::Date(Lie::ClaimSince, since),
    ]
}

/// The parts of the tag `tag`, whose words are of the lie `lie`, and then
/// the parts `and`.
fn token<'a>(
    tag: &'a mut Token,
    lie: Lie,
    and: impl IntoIterator<Item = Part<'a>>,
) -> Vec<Part<'a>> {
    let Token { key, text } = tag;
    let tag = [Part::NotInWords(key), Part::Text(lie, text)];
    tag.into_iter().chain(and).collect()
}

/// The parts of a tag that counts first, `first`.
fn first(first: &mut First) -> Vec<Part<'_>> {
    let First { tag, was } = first;
    token(tag, Lie::FirstCountsTag, [Part::Text(Lie::FirstWas, was)])
}

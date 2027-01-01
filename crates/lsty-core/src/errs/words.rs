//! The words of every message: the one place a clause turns into text.

mod fail;

use std::{borrow::Cow, fmt, fmt::NumBuffer, mem};

use super::{
    Guard, Name, Source,
    clause::{
        Added, After, Back, Before, Blocker, ById, Call, Clause, Count, Did,
        Fail, Failed, File, First, Fixed, Given, Hidden, Hint, Losses, Notice,
        Of, Pass, Phrase, Reach, Screen, Settle, Show, Shown, Skip, Status,
        Tasks, Waits, Way, Words,
    },
    quote,
    said::Part,
};

/// What sets `next` apart from the clause `prev` before it: a colon after
/// the words of an undo, whether it ran or can't, and nothing before what
/// follows a refusal.
pub(super) const fn between(prev: &Clause, next: &Clause) -> &'static str {
    match (prev, next) {
        (Clause::Way(..), _) => ": ",
        (Clause::Screen(Screen::Filter(_)), _)
        | (
            _,
            Clause::Tail(..)
            | Clause::Screen(
                Screen::Hidden(_)
                | Screen::Shows(..)
                | Screen::NewId(..)
                | Screen::RenewId(..),
            ),
        ) => "",
        _ => "; ",
    }
}

/// The words of `LIST_CHANGED` and of the notices that begin with it.
macro_rules! list_changed {
    ($($then:literal)?) => {
        concat!("the list changed \u{2014} ", $($then)?)
    };
}

/// The words a hint and a refusal say of an id.
macro_rules! id_kept {
    () => {
        "an id is never changed"
    };
}

/// Text a message is given: owned text is kept as it is, borrowed text
/// borrowed.
trait Text<'a> {
    fn bytes(self) -> Cow<'a, [u8]>;
}

impl<'a, T: AsRef<[u8]> + ?Sized> Text<'a> for &'a T {
    fn bytes(self) -> Cow<'a, [u8]> {
        Cow::Borrowed(self.as_ref())
    }
}

impl<'a> Text<'a> for String {
    fn bytes(self) -> Cow<'a, [u8]> {
        Cow::Owned(self.into_bytes())
    }
}

impl<'a> Text<'a> for Vec<u8> {
    fn bytes(self) -> Cow<'a, [u8]> {
        Cow::Owned(self)
    }
}

/// The text and the names of a message, built in order.
#[derive(Default)]
struct W<'a>(Vec<Part<'a>>);

impl<'a> W<'a> {
    fn t(mut self, text: impl Text<'a>) -> Self {
        let text = text.bytes();
        if !text.is_empty() {
            self.0.push(Part::Text(text));
        }
        self
    }

    /// ` ` and the guard of a hint, for the line of this `text`.
    fn guard(mut self, text: &'a Guard) -> Self {
        self = self.t(" ");
        self.0.push(Part::Guard(text));
        self
    }

    fn n(mut self, name: &'a Name) -> Self {
        self.0.push(Part::Name(name));
        self
    }

    /// A command the caller runs, as the call ran: its list and its actor;
    /// after its `keys`.
    fn lsty(self, keys: Before) -> Self {
        self.t(before(keys)).program()
    }

    /// How a command starts.
    fn program(mut self) -> Self {
        self.0.push(Part::Lsty);
        self
    }

    /// The refused call given again, where a shell can read it back: only
    /// an agent's is, so no keys come before it.
    fn again(mut self, call: &'a ById) -> Self {
        self.0.push(Part::Again(call));
        self
    }

    fn list(mut self, names: &'a [Name]) -> Self {
        self.0.push(Part::Names(names));
        self
    }

    fn blockers(mut self, blockers: &'a [Blocker]) -> Self {
        self.0.push(Part::Blockers(blockers));
        self
    }

    /// ` is blocked by` the blockers, on a cycle when `cycle`.
    fn blocked(self, blockers: &'a [Blocker], cycle: bool) -> Self {
        self.t(" is blocked by ").blockers(blockers).t(if cycle {
            " (dependency cycle)"
        } else {
            ""
        })
    }

    /// `then` when there is one.
    fn opt<T>(
        self,
        then: Option<T>,
        put: impl FnOnce(Self, T) -> Self,
    ) -> Self {
        match then {
            Some(then) => put(self, then),
            None => self,
        }
    }

    fn arrows(mut self, names: &'a [Name]) -> Self {
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self = self.t(" → ");
            }
            self = self.n(name);
        }
        self
    }

    fn join(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }
}

/// The parts of `clause`.
pub(super) fn parts(clause: &Clause) -> Vec<Part<'_>> {
    said(clause).0
}

fn said(clause: &Clause) -> W<'_> {
    let w = W::default();
    match clause {
        Clause::Of(name, of) => of_task(w.n(name), of),
        Clause::Moved {
            first,
            second,
            back,
        } => moved(w.n(first), second.as_ref(), *back),
        Clause::Archived(file, at) => w
            .t(format!("archived to {}", file.name))
            .opt(at.as_ref(), |w, at| w.t(" as ").n(at)),
        Clause::FinishedMove(at, _) => {
            w.t("finished an interrupted move of ").n(at)
        }
        Clause::Relinked(names) => w.t("relinked ").list(names),
        Clause::Unblocked(names) => w.t("unblocked ").list(names),
        Clause::Followed(names, now) => followed(w, names, now),
        Clause::Cycle(path, there) => {
            let is = " is a dependency cycle";
            w.arrows(path).t(if *there { is } else { WOULD_LOOP })
        }
        Clause::Blocked(name, blockers, cycle) => {
            w.t("task ").n(name).blocked(blockers, *cycle)
        }
        Clause::Mismatch(name, actual, expected) => w.t("task ").n(name).t(
            format!(" is {}, expected {}", quote(actual), quote(expected)),
        ),
        Clause::Twins(id, lines, also) => w
            .t(format!("id:{id} is on {lines} lines"))
            .opt(also.first(), |w, _| w.t(", also on ").list(also)),
        Clause::IdTaken(id, by) => w.t(format!("id:{id} is taken by ")).n(by),
        Clause::IdInBoth(id, File { name: todo, .. }, done) => w.t(format!(
            "id:{id} is in {todo} and {}; using the {todo} copy",
            done.name
        )),
        Clause::IdOnLinesOf(id, lines, file) => {
            w.t(format!("id:{id} is on {lines} lines of {}", file.name))
        }
        Clause::IdLeftIn(id, lines, file) => w.t(format!(
            "id:{id} is on {lines} lines; left in {}",
            file.name
        )),
        Clause::NoTask(typed) => w.t(format!("no task {typed}")),
        Clause::Unrestored(all) => unrestored(w, all),
        Clause::Count(count) => w.t(counting(count)),
        Clause::Logged(text) | Clause::Command(text) => w.t(text),
        Clause::Pending(files, settle) => w.t(pending(files, *settle)),
        Clause::Stopped(written, left) => w.t(stopped(written, left)),
        Clause::Fail(fail) => w.t(fail::words(fail)),
        Clause::TakesNoTasks(name) => w.t(name).t(" takes no selected tasks"),
        Clause::NothingReady(skips) => w.t(nothing_ready(skips)),
        Clause::Said(said) => w.t(fixed_words(*said)),
        Clause::Hint(keys, hint) => hinted(w, *keys, hint),
        Clause::Tail(keys, hint) => hinted(w.t(" \u{2014} "), *keys, hint),
        Clause::Way(way, true) => w.t(way_words(*way, "undid", "redid")),
        Clause::Way(way, false) => {
            w.t("can't ").t(way_words(*way, "undo", "redo"))
        }
        Clause::Screen(screen) => on_screen(w, screen),
    }
}

/// What became of the write that stopped, of `files`.
fn pending(files: &[String], settle: Settle) -> String {
    let files = files.join(", ");
    match settle {
        Settle::Finished => {
            format!("finished the write that stopped: {files}")
        }
        Settle::Changed => {
            format!(
                "did not finish the write that stopped: {files} changed since"
            )
        }
        Settle::Failed => {
            format!("did not finish the write that stopped: {files}")
        }
    }
}

/// What a write that stopped wrote, and what it did not: `done.txt was
/// written, todo.txt was not`.
fn stopped(written: &[String], left: &[String]) -> String {
    let was = |files: &[String]| if files.len() == 1 { "was" } else { "were" };
    format!(
        "{} {} written, {} {} not",
        written.join(" and "),
        was(written),
        left.join(" and "),
        was(left),
    )
}

/// ` moved` (`back` or not) of a task, then where to, or back from.
fn moved<'a>(w: W<'a>, second: Option<&'a Name>, back: bool) -> W<'a> {
    w.t(if back { " moved back" } else { " moved" })
        .opt(second, |w, second| {
            w.t(if back { " from " } else { " to " }).n(second)
        })
}

/// `undo` or `redo`, as `way` is.
const fn way_words(
    way: Way,
    undo: &'static str,
    redo: &'static str,
) -> &'static str {
    match way {
        Way::Undo => undo,
        Way::Redo => redo,
    }
}

/// The dependents of one file whose `dep:` followed a task to the id
/// `now`. An archived task waits for nothing: its line only names the id.
fn followed<'a>(w: W<'a>, names: &'a [Name], now: &'a str) -> W<'a> {
    let done = names.first().is_some_and(|n| n.source == Source::Done);
    let verb = match (done, names.len()) {
        (false, 1) => "waits for",
        (false, _) => "wait for",
        (true, 1) => "links to",
        (true, _) => "link to",
    };
    w.list(names).t(format!(" now {verb} id:{now}"))
}

/// A stop, what the task waits for when a task is named, and whose claim
/// it took.
fn task_stopped<'a>(
    w: W<'a>,
    names: &'a [Name],
    holder: Option<&'a Vec<u8>>,
) -> W<'a> {
    w.t(if names.is_empty() {
        " stopped"
    } else {
        " stopped: waits for "
    })
    .list(names)
    .opt(holder, |w, h| w.t(" (was claimed by ").t(h).t(")"))
}

fn of_task<'a>(w: W<'a>, of: &'a Of) -> W<'a> {
    match of {
        Of::Fixed(fixed) => w.t(fixed_words(*fixed)),
        Of::Started(by) => w
            .t(" started")
            .opt(by.as_deref(), |w, by| w.t(format!(" by {by}"))),
        Of::StartedBy(by, text) => w.t(format!(" started by {by}: ")).t(text),
        Of::Resumed(text) => w.t(" resumed: ").t(text),
        Of::StartsOn(day) => w.t(format!(" starts on {day}")),
        Of::Done(wontdo, text) => {
            w.t(if *wontdo { " won't do: " } else { " done: " }).t(text)
        }
        Of::Due(day) => w.t(format!(" due {day}")),
        Of::Waits(how, names, _) => w.t(waits(*how)).list(names),
        Of::Stopped(names, holder) => task_stopped(w, names, holder.as_ref()),
        Of::BlockedBy(blockers, cycle) => w.blocked(blockers, *cycle),
        Of::Line(raw) => w.t(" ").t(raw),
        Of::HasNo(tag) => w.t(" has no ").t(tag),
        Of::HasNoTerm(term) => w.t(" has no ").t(quote(term)),
        Of::Untagged(tag) => w.t(" untagged ").t(tag),
        Of::Tagged(tag) => w.t(" tagged ").t(&tag.text),
        Of::AlreadyHas(tag) => w.t(" already has ").t(&tag.text),
        Of::Reset(old, new) => w.t(" ").t(old).t(" is now ").t(&new.text),
        Of::NotDates(bad) => not_kept(w, true, bad),
        Of::NotValid(bad) => not_kept(w, false, bad),
        Of::FirstCounts(firsts) => first_counts(w, firsts),
        Of::IsId(id, unchanged) => w.t(format!(
            " is id:{id}{}",
            if *unchanged { " (unchanged)" } else { "" }
        )),
        Of::IsNowId(now, was) => {
            w.t(format!(" is now id:{now} (was id:{was})"))
        }
        Of::AlreadyHasId(id) => w.t(format!(" already has id:{id}")),
        Of::Reopened(at, back) => reopened(w, at.as_ref(), back.as_ref()),
        Of::AlreadyIn(file) => w.t(format!(" is already in {}", file.name)),
        Of::Pass(why, due) => w
            .t(format!(" is {}", pass_words(*why)))
            .opt(due.as_ref(), |w, day| w.t(format!(" {day}"))),
        Of::Prioritized(p) => w.t(format!(" prioritized ({p})")),
        Of::Reprioritized(from, to) => {
            w.t(format!(" re-prioritized from ({from}) to ({to})"))
        }
        Of::HasPriority(p) => w.t(format!(" already has priority ({p})")),
        Of::Added(how, id, text) => w
            .t(added(*how, id.is_some()))
            .t(id.as_deref().unwrap_or_default())
            .t(": ")
            .t(text),
        Of::NextAdded(next, why) => {
            w.t(" next: ").t(next).t(format!(" ({why})"))
        }
        Of::Claim(how, holder, yours, since) => w
            .t(phrase(*how))
            .t(holder)
            .t(if *yours { NOW_YOURS } else { "" })
            .opt(since.as_ref(), |w, at| w.t(format!(" since {at}"))),
    }
}

/// The values `bad` a task has, which are not dates when `dates`, or else
/// not valid.
fn not_kept<'a>(w: W<'a>, dates: bool, bad: &'a [Vec<u8>]) -> W<'a> {
    let tail = match (dates, bad.len()) {
        (true, 1) => "is not a date",
        (true, _) => "are not dates",
        (false, 1) => "is not valid",
        (false, _) => "are not valid",
    };
    w.t(" has ").t(bad.join(&b", "[..])).t(", which ").t(tail)
}

/// ` already has` the tag of each key that counted, then that the first
/// one counts, or which tags put before it come first now.
fn first_counts<'a>(w: W<'a>, firsts: &'a [First]) -> W<'a> {
    let had: fn(&First) -> &[u8] = |f| f.was.as_deref().unwrap_or(&f.tag.text);
    let ahead = firsts.iter().filter(|f| f.was.is_some());
    let ahead: Vec<_> = ahead.map(|f| &f.tag.text[..]).collect();
    let counts = match ahead.len() {
        0 => "the first one counts",
        1 => " comes first and counts",
        _ => " come first and count",
    };
    w.t(" already has ")
        .t(firsts.iter().map(had).collect::<Vec<_>>().join(&b", "[..]))
        .t("; ")
        .t(ahead.join(&b", "[..]))
        .t(counts)
}

/// ` reopened`, as the row `at` when it moved, and whose claim it is back
/// to.
fn reopened<'a>(
    w: W<'a>,
    at: Option<&'a Name>,
    back: Option<&'a Back>,
) -> W<'a> {
    let w = match at {
        Some(at) => w.t(" reopened as ").n(at),
        None => w.t(" reopened"),
    };
    match back {
        Some(Back::To(holder)) => w.t("; back to ").t(holder),
        Some(Back::YoursAgain) => w.t("; yours again"),
        Some(Back::NowYours) => w.t(NOW_YOURS),
        None => w,
    }
}

/// What a task added says before its id, `with_id` or not.
const fn added(how: Added, with_id: bool) -> &'static str {
    match (how, with_id) {
        (Added::Added, false) => " added",
        (Added::Added, true) => " added as id:",
        (Added::Found, false) => " already there",
        (Added::Found, true) => " already there as id:",
        (Added::Named, _) => " already there, now id:",
    }
}

/// What a note of a claim a human's key ended says last when the human has
/// it now.
const NOW_YOURS: &str = "; now yours";

const fn phrase(how: Phrase) -> &'static str {
    match how {
        Phrase::Is => " is claimed by ",
        Phrase::TakenOver => " taken over from ",
        Phrase::Was => " was claimed by ",
    }
}

const fn waits(how: Waits) -> &'static str {
    match how {
        Waits::Does => " waits for ",
        Waits::Now => " now waits for ",
        Waits::Already => " already waits for ",
        Waits::NoLonger => " no longer waits for ",
        Waits::DoesNot => " does not wait for ",
    }
}

const fn fixed_words(fixed: Fixed) -> &'static str {
    match fixed {
        Fixed::Deleted => " deleted",
        Fixed::Stopped => " stopped",
        Fixed::Unchanged => " unchanged",
        Fixed::AlreadyOpen => " is already open",
        Fixed::NoDueDate => " has no due date",
        Fixed::DueCleared => " due date cleared",
        Fixed::NotArchived => " is not archived",
        Fixed::WouldBeEmpty => " would be empty",
        Fixed::NotStarted => " is not started",
        Fixed::TargetAndAnchor => " is both a target and the anchor",
        Fixed::TwoPriorities => " is given two different priorities",
        Fixed::EditedMeanwhile => " changed while it was being edited",
        Fixed::ClaimByText => ": a text edit can't change a claim",
        Fixed::StampByText => ": a text edit can't change a stamp",
        Fixed::IdNeverChanged => concat!(": ", id_kept!()),
        Fixed::PriorityByTag => ": a priority isn't set by tag",
        Fixed::AlreadyGone => " already gone",
        Fixed::IsDone => " is done",
        Fixed::IsArchived => " is archived",
        Fixed::NoLongerMatches => " no longer matches the filter",
        Fixed::BadRec => " has a bad rec: value; no next occurrence",
        Fixed::SeriesEnded => " has rec:; the series ended",
        Fixed::AlreadyThere => " is already there",
        Fixed::AlreadyAtTop => " is already at the top",
        Fixed::AlreadyAtEnd => " is already at the end",
        Fixed::Deprioritized => " deprioritized",
        Fixed::NoPriority => " has no priority",
        Fixed::NothingChanged => "nothing changed",
        Fixed::NothingToArchive => "nothing to archive",
        Fixed::NoDuplicates => "no duplicates",
        Fixed::NewTaskWaits => {
            "a new task can't start while it waits for another"
        }
        Fixed::ListChanged => LIST_CHANGED,
        Fixed::EmptyTask => "empty task",
        Fixed::NoSuchTask => "no such task",
    }
}

/// What a refusal says when the list changed under what was under way.
pub const LIST_CHANGED: &str = list_changed!("look again");

fn counting(count: &Count) -> String {
    let tasks = |n| counted(n, "task");
    match count {
        Count::Tasks(n, what) => {
            format!("{} {}", tasks(*n), tasks_word(*what))
        }
        Count::Archived(n, file) => {
            format!("archived {} to {}", tasks(*n), file.name)
        }
        Count::Blanks(n) => format!("removed {}", counted(*n, "blank line")),
        Count::Duplicates(n) => {
            format!("removed {}", counted(*n, "duplicate task"))
        }
        Count::Stale(n) => format!("{} skipped", counted(*n, "stale claim")),
        Count::Pasted(n, moved, joined) => {
            let head = format!("pasted {}", tasks(*n));
            if moved == n {
                format!("moved {}", tasks(*moved))
            } else if *moved > 0 {
                format!("{head} ({} moved)", tasks(*moved))
            } else if *joined > 0 {
                format!("{head} (joined from {joined} lines)")
            } else {
                head
            }
        }
        Count::Yanked(n) => format!("yanked {}", tasks(*n)),
        Count::Dropped => "p pastes the lost text, if any".into(),
    }
}

/// What a count of tasks says of them.
pub(crate) const fn tasks_word(what: Tasks) -> &'static str {
    match what {
        Tasks::Did(Did::Done) => "done",
        Tasks::Did(Did::WontDo) => "won't do",
        Tasks::Did(Did::Started) => "started",
        Tasks::Did(Did::Stopped) => "stopped",
        Tasks::Did(Did::DueToday) => "due today",
        Tasks::Passed(why) => pass_words(why),
        Tasks::Changed(true) => "changed",
        Tasks::Changed(false) => "unchanged",
        Tasks::Moved => "moved",
        Tasks::NotDone => "not done",
        Tasks::AlreadyArchived => "already archived",
    }
}

/// `n` of `what`: `1 task`, `2 tasks`.
#[must_use]
pub fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Adds to `out` what became of `n` of the dependents of `id`, in the words
/// for `one` and for `more`: `a dependent of a is gone`, `2 dependents of a
/// are gone`.
fn dependents(
    out: &mut String,
    (id, n): (&str, usize),
    [one, more]: [&str; 2],
) {
    if n == 1 {
        out.push_str("a dependent of ");
    } else {
        out.push_str(n.format_into(&mut NumBuffer::new()));
        out.push_str(" dependents of ");
    }
    out.push_str(id);
    out.push_str(if n == 1 { one } else { more });
}

/// What follows a loop that a write would close.
const WOULD_LOOP: &str = " would be a dependency cycle";

/// For each id, how many of its dependents are gone, which changed since, the
/// loop one would be on, which others would be on one too, and that their
/// `dep:` is not restored. It is one text up to a task it names, as one paste
/// may say this of thousands of ids.
fn unrestored<'a>(mut w: W<'a>, all: &'a [Losses]) -> W<'a> {
    // the words from one task to the next fit it: one growing takes three
    let empty = || String::with_capacity(64);
    let mut text = empty();
    for l in all {
        if l.gone > 0 {
            dependents(
                &mut text,
                (&l.id, l.gone),
                [" is gone; ", " are gone; "],
            );
        }
        if l.lost > 0 {
            dependents(&mut text, (&l.id, l.lost), [" changed since; "; 2]);
        }
        if !l.changed.is_empty() {
            w = w.t(mem::replace(&mut text, empty())).list(&l.changed);
            text.push_str(" changed since; ");
        }
        if !l.path.is_empty() {
            w = w.t(mem::replace(&mut text, empty())).arrows(&l.path);
            text.push_str(WOULD_LOOP);
            text.push_str("; ");
        }
        if !l.looped.is_empty() {
            w = w.t(mem::replace(&mut text, empty())).list(&l.looped);
            text.push_str(" would be on one too; ");
        }
        if leaves_off(l) {
            text.push_str("dep:");
            text.push_str(&l.id);
            text.push_str(" not restored; ");
        }
    }
    // the `; ` after the last
    text.pop();
    text.pop();
    w.t(text)
}

/// Whether a dependent that is there is not given its link.
fn leaves_off(l: &Losses) -> bool {
    let named = [&l.changed, &l.path, &l.looped];
    l.lost > 0 || named.iter().any(|names| !names.is_empty())
}

/// What a count of the tasks passed over says of them.
pub const fn pass_words(why: Pass) -> &'static str {
    match why {
        Pass::AlreadyDone => "already done",
        Pass::AlreadyWontdo => "already won't do",
        Pass::Archived => "already archived",
        Pass::Underway => "already underway",
        Pass::NotUnderway => "not underway",
        Pass::AlreadyDue => "already due",
    }
}

fn nothing_ready(skips: &[(usize, Skip)]) -> String {
    let reasons: Vec<String> = skips
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|&(n, why)| {
            let why = match why {
                Skip::Blocked => "blocked",
                Skip::Later => "later",
                Skip::Claimed => "claimed",
            };
            format!("{} {why}", counted(n, "task"))
        })
        .collect();
    if reasons.is_empty() {
        "nothing ready".to_owned()
    } else {
        format!("nothing ready ({})", reasons.join(", "))
    }
}

/// The words of `hint`, its command after `keys`.
fn hinted<'a>(w: W<'a>, keys: Before, hint: &'a Hint) -> W<'a> {
    match hint {
        Hint::Run(call) => ran(w.t("use ").lsty(keys), call),
        Hint::Undep(task, on) => {
            let w = w.t("use ").lsty(keys).t("undep ").n(task).t(" on");
            on.iter().fold(w, |w, b| w.t(" ").n(b)).t(" first")
        }
        Hint::Blocked(or) => {
            let w = w.t("finish what it waits for first");
            match or {
                Some(or) => hinted(w.t(", or "), keys, or),
                None => w,
            }
        }
        Hint::StartFirst(call) => {
            ran(w.t("start it first: ").lsty(keys), call)
        }
        Hint::NewId(at, expect) => w
            .t("use ")
            .lsty(keys)
            .t("id ")
            .n(at)
            .guard(expect)
            .t(" to give one a new id"),
        Hint::RenewId(at, expect) => w
            .t("use ")
            .lsty(keys)
            .t("id ")
            .n(at)
            .guard(expect)
            .t(" to give it a new id"),
        Hint::ById(by) => by_id(w, keys, by),
        Hint::PriorityFirst(p) => {
            w.t(format!("give the priority first, as ({p})"))
        }
        // no command to type as it is
        Hint::Usage(synopsis) => w.t("usage: ").program().t(synopsis),
        Hint::Words(words) => hint_words(w, keys, *words),
        Hint::KeptIn(path) => w.t(format!("your text is in {path}")),
        Hint::NowOn(id, names) => {
            w.t(format!("id:{id} is now on ")).list(names)
        }
    }
}

/// The words of `call`: its command, the tasks it names, their guards and
/// the words after.
fn ran<'a>(w: W<'a>, call: &'a Call) -> W<'a> {
    let mut w = w.t(call.verb().name());
    // with room for the words after them, for which it would double
    w.0.reserve(call.names().len() + 2 * call.guards().len() + 8);
    w.0.extend(call.names().iter().map(Part::Name));
    let w = call.guards().iter().fold(w, W::guard);
    let w = options(w, call.given());
    match call.after() {
        After::None => w,
        After::First => w.t(" first"),
        After::IgnoreBlocked => w.t(" --ignore-blocked"),
        After::Priority(p) => w.t(format!(" {p}")),
    }
}

/// The options of the refused call that the command repeats.
fn options(w: W<'_>, given: Given) -> W<'_> {
    let w = if given.takeover {
        w.t(" --takeover")
    } else {
        w
    };
    match given.archive {
        Some(true) => w.t(" --archive"),
        Some(false) => w.t(" --no-archive"),
        None => w,
    }
}

/// A hint that names tasks by id in place of their numbers.
fn by_id<'a>(w: W<'a>, keys: Before, by: &'a ById) -> W<'a> {
    match by {
        ById::Use(verb, handle, expect, given) => {
            let w = w
                .t("use id: \u{2014} ")
                .lsty(keys)
                .t(format!("{} {handle}", verb.name()))
                .guard(expect);
            options(w, *given)
        }
        ById::Call(id, ..) => w.t(format!("use id:{id}")).again(by),
        ById::Each(each) => {
            let mut list = String::new();
            for (id, handle) in each {
                let sep = if list.is_empty() { "use id:" } else { ", id:" };
                list.extend([sep, id, " for ", handle]);
            }
            w.t(list)
        }
    }
}

fn hint_words(w: W<'_>, keys: Before, words: Words) -> W<'_> {
    match words {
        Words::Help => w.t("run \"").lsty(keys).t("help\""),
        Words::HelpCommands => {
            w.t("run \"").lsty(keys).t("help\" for the commands")
        }
        Words::Ended => w.t("ended: is written by lsty do"),
        Words::OwnBlocked => w.t("work on the blocker or stop the claim"),
        Words::Unstarted => w.t("write it without started:"),
        Words::Claimed => w
            .t("pick another task with ")
            .lsty(keys)
            .t("next; pass --takeover only when told to"),
        Words::Takeover => w.t("use --takeover"),
        Words::NextWrite => w.t("the next write finishes it"),
        Words::Addm => w.t("use ").lsty(keys).t("addm for several tasks"),
        Words::IdEachLine => w.t("write id:ID in each line"),
        Words::PrefixWord => {
            w.t("the text is only a prefix-like word; reword it first")
        }
        Words::StampWord => {
            w.t("the text would start with a stamp-like word; reword it first")
        }
        Words::TagForms => w.t("use +name, @name or key:value"),
        Words::RefForms => w.t("use 12, id:k3f9 or done:12"),
        Words::AgentIds => {
            w.t("leave the id out; read it back with --print-id or --json")
        }
        Words::NoRefs => w.t("leave out the task numbers or ids"),
        Words::AfterId => w.t("use --after id:\u{2026}"),
        Words::OneId => w.t("a task has one id"),
        Words::IdKept => w.t(id_kept!()),
        Words::Bar => w.t("write a|b, without spaces around the bar"),
        Words::Dd => w.t("use ").t(before(keys)).t("dd to delete"),
        Words::AddThenDo => w.t("add it, then do it"),
        Words::AddOpenThenDo => w.t("add it open, then do it"),
        Words::AddThenStart => w.t("add it, then start it"),
        Words::OwnerOrHuman => w.t("set LSTY_OWNER, or pass --human"),
        Words::OwnerPerWorker => w.t("set LSTY_OWNER, one name per worker"),
        Words::CheckFile => w.t("check the path given with --file"),
        Words::CheckTodoFile => w.t("check TODO_FILE"),
        Words::CheckTodoDir => w.t("check TODO_DIR"),
        Words::CheckDefaultFile => w.t("check default_file in config.toml"),
        Words::NoTodoFound => w.t(
            "no todo.txt was found from here upwards; set TODO_FILE or pass \
             --file",
        ),
    }
}

/// What the list says when `what` failed for `why`.
fn failed(what: &Failed, why: &Fail) -> String {
    match what {
        Failed::Open(path) => format!("can't open {path}: {why}"),
        Failed::SaveTheme => format!("can't save the theme: {why}"),
        Failed::SaveSession => format!("can't save session state: {why}"),
        Failed::Save(keys) => format!("can't save {keys}: {why}"),
        Failed::Editor => format!("editor exited: {why}"),
        Failed::Watch(file) => {
            format!("can't watch {file}: {why}; reloading every minute")
        }
    }
}

/// `said`, and the step that does what it `does`: `key`, or its `command`
/// where the key would act on other tasks.
fn led(
    said: String,
    reach: &Reach,
    (key, command): (&str, &str),
    does: &str,
) -> String {
    let (keys, step) = match reach {
        Reach::Key(keys) => (keys, key.to_owned()),
        Reach::Rows(keys, rows) => {
            let rows: Vec<_> = rows.iter().map(ToString::to_string).collect();
            (keys, format!(":{command} {}", rows.join(",")))
        }
        Reach::Away => return said,
    };
    format!("{said} — {}{step} {does}", before(*keys))
}

/// `said` of closed tasks, and the step that `reopens` them.
fn led_to_x(said: String, reach: &Reach, reopens: &str) -> String {
    led(said, reach, ("x", "reopen"), reopens)
}

/// The `keys` a command or a key comes after, and `, then`; nothing for
/// none.
fn before(keys: Before) -> String {
    match keys {
        Before::Esc(0) => String::new(),
        Before::Esc(n) => format!("{}, then ", "<Esc>".repeat(n)),
        Before::EscGv => "<Esc>gv, then ".to_owned(),
        Before::Discard => "<C-g>, then ".to_owned(),
    }
}

/// The steps that show a task no row shows: `gc shows`, before the task.
fn shows(show: &Show) -> String {
    let names: Vec<_> = show.switches().iter().map(|w| w.label()).collect();
    let switches = names.split_last().map(|(last, rest)| {
        if rest.is_empty() {
            format!("the {last} switch in [5] Filters")
        } else {
            let rest = rest.join(", ");
            format!("the {rest} and {last} switches in [5] Filters")
        }
    });
    let gc = show.gc().then(|| "gc".to_owned());
    let steps: Vec<_> = gc.into_iter().chain(switches).collect();
    let step = before(show.keys()) + &steps.join(" and ");
    let many = usize::from(show.gc()) + names.len() > 1;
    let shows = if many { "show" } else { "shows" };
    format!("{step} {shows}")
}

/// That reopening would leave the tasks `names` empty, and what deletes
/// them.
fn emptied(names: &[Shown], reach: &Reach) -> String {
    let (has, deletes) = match names {
        [_] => ("has", "deletes it"),
        _ => ("have", "deletes them"),
    };
    let names: Vec<String> = names.iter().map(ToString::to_string).collect();
    let said = format!("{} {has} nothing to reopen", names.join(", "));
    led(said, reach, ("dd", "del"), deletes)
}

fn on_screen<'a>(w: W<'a>, screen: &'a Screen) -> W<'a> {
    let words = match screen {
        Screen::Notice(notice) => notice.words().to_owned(),
        Screen::Busy(file) => fail::busy(file),
        Screen::Archived(name, reach) => {
            led_to_x(format!("{name} is archived"), reach, "reopens it")
        }
        Screen::Closed(name, reach) => {
            led_to_x(format!("{name} is done"), reach, "reopens it")
        }
        Screen::AllDone(reach) => {
            led_to_x("all are done".to_owned(), reach, "reopens them")
        }
        Screen::NoId(name, reach) => {
            let said = format!("{name} is archived and has no id");
            led_to_x(said, reach, "reopens it first")
        }
        Screen::IdFindsNone(name, reach) => {
            let why = "its id finds no single task";
            let said = format!("{name} is archived and {why}");
            led_to_x(said, reach, "reopens it first")
        }
        Screen::Emptied(names, reach) => emptied(names, reach),
        Screen::Sorted(field, keys) => {
            let keys = before(*keys);
            format!("sorted by {field} — {keys}:sort manual for manual order")
        }
        Screen::Opened(what) => format!("opened {what}"),
        Screen::Set(words, path) => saved(words, path.as_deref()),
        Screen::Theme(name, path) => {
            saved(&format!("theme {name}"), path.as_deref())
        }
        Screen::Hidden(show) => format!(", not shown — {} it", shows(show)),
        Screen::Shows(show, at) => format!(" — {} {at}", shows(show)),
        Screen::NewId(at, keys) => {
            format!(" — {}:id {at} gives one a new id", before(*keys))
        }
        Screen::RenewId(at, keys) => {
            format!(" — {}:id {at} gives it a new id", before(*keys))
        }
        Screen::Sticky => "hides at the next key or in 2 seconds".to_owned(),
        Screen::Links(n) => format!("this task has {}", counted(*n, "link")),
        Screen::Failed(what, why) => failed(what, why),
        Screen::Warning(source, said, of) => {
            let mut w = w.t(format!("{source}: "));
            let mut prev = None;
            for clause in said.clauses() {
                let set = prev.map_or("", |p| between(p, clause));
                w = w.t(set).join(self::said(clause));
                prev = Some(clause);
            }
            return w.opt(of.as_ref(), |w, (at, all)| {
                w.t(format!(" ({at} of {all})"))
            });
        }
        Screen::Filter(name) => format!("filters: {}: ", quote(name)),
        Screen::Value(shown) => shown.clone(),
    };
    w.t(words)
}

fn saved(what: &str, path: Option<&str>) -> String {
    match path {
        Some(path) => format!("{what} saved to {path}"),
        None => format!("{what} for this session"),
    }
}

impl Hidden {
    /// The name of its switch in the Filters panel.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Later => "Later",
            Self::Blocked => "Blocked",
            Self::Done => "Done",
            Self::Archive => "Archive",
        }
    }
}

impl Notice {
    /// The words of the notice.
    pub const fn words(self) -> &'static str {
        match self {
            Self::Refused => {
                list_changed!("look again; <Esc> drops your edit")
            }
            Self::DepRefused => {
                list_changed!("<Esc> drops it, or delete the dep:")
            }
            Self::Gone => "the task is gone",
            Self::DueToday => "already due today or done",
            Self::SomeDone => "some are done — nothing changed",
            Self::SomeArchived => "some are archived — nothing changed",
            Self::PutBack => "put back as it was",
            Self::NoLink => "no link on this task",
            Self::NoLastVisual => "no selection to select again",
            Self::VisualNotShown => "the selection is not shown",
            Self::NoJumpBack => "no earlier jump",
            Self::NoUndo => "nothing to undo",
            Self::NoRedo => "nothing to redo",
            Self::NoFilters => "no filters to clear",
            Self::FiltersCleared => "filters cleared",
            Self::Unreadable => {
                "clipboard not readable \u{2014} pasted the last yank"
            }
            Self::Discarded => "edit discarded — u restores",
            Self::Alike => "built-in themes look alike at 16 colours",
            Self::NoTags => "no projects or contexts to filter by",
            Self::NoBox => "no box to go back to",
            Self::CopiedInstead => "copied it instead",
            Self::Cycle => "dependency cycle",
            Self::NoPrerequisite => "missing prerequisite",
            Self::NothingMatches => "nothing matches",
            Self::TooSmall => "terminal too small",
        }
    }
}

impl Status {
    /// The words of the status line.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Deleted(file) => format!("{file} deleted"),
            Self::LastRead(file) => {
                format!("{file} is busy; showing the last state read")
            }
            Self::Copies(1) => "sync conflict copy".to_owned(),
            Self::Copies(n) => format!("{n} sync conflict copies"),
            Self::Blocks(name) => format!("blocks {name}"),
        }
    }
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Row(row) => write!(f, "{row}"),
            Self::Line(nr) => write!(f, "line {nr}"),
            Self::Done(nr) => write!(f, "done:{nr}"),
            Self::Id(id) => write!(f, "id:{id}"),
            Self::Words(text) | Self::Typed(text) => f.write_str(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::Date;

    use super::*;
    use crate::{
        errs::{
            Fail, Invalid, Msg, Nr, Place, SetIn, Source, TaskWords, Token,
            Verb, render_all,
        },
        priority::Priority,
        todotxt::Line,
    };

    fn day() -> Date {
        Date::constant(2026, 1, 2)
    }

    /// (name, line, its plain words, the words a message names it by)
    type Text = (&'static str, &'static str, &'static str, &'static str);

    const TEXTS: [Text; 19] = [
        (
            "project, context and tag removed",
            "(A) 2026-09-20 Call client +work @phone due:2026-09-29",
            "Call client",
            "Call client",
        ),
        (
            "runs of spaces collapse",
            "Add  CLI +spec02   ls id:k3f9",
            "Add CLI ls",
            "Add CLI ls",
        ),
        (
            "token in the middle",
            "Call +work client",
            "Call client",
            "Call client",
        ),
        (
            "only tokens",
            "+work @phone due:2026-09-29",
            "",
            "+work @phone due:2026-09-29",
        ),
        (
            "done line drops marker and dates",
            "x 2026-09-28 2026-09-20 Fix bug +work",
            "Fix bug",
            "Fix bug",
        ),
        ("words keep source order", "c b a", "c b a", "c b a"),
        ("tabs become single spaces", "a\tb", "a b", "a b"),
        ("blank line", "   ", "", ""),
        ("leading space in description", "(A)  Buy", "Buy", "Buy"),
        ("lone x", "x", "x", "x"),
        ("tags only", "+proj id:k  ", "", "+proj id:k"),
        (
            "tags only, done, stamps set aside",
            "x 2026-01-02 2026-01-01 +proj id:k",
            "",
            "+proj id:k",
        ),
        (
            "tags only, claim tags set aside",
            "+proj started:2026-09-29T0700Z owner:a1 id:k",
            "",
            "+proj id:k",
        ),
        (
            "tags only, won't do tags set aside",
            "x 2026-01-02 +proj wontdo:true ended:2026-01-02 id:k",
            "",
            "+proj id:k",
        ),
        (
            "priority and a tag",
            "(A) 2026-01-01 due:2026-02-03",
            "",
            "due:2026-02-03",
        ),
        (
            "only a date",
            "x 2026-01-02 2026-01-01",
            "2026-01-01",
            "2026-01-01",
        ),
        ("only a mark", "x ", "", "x"),
        ("only a priority", "(A) ", "", "(A)"),
        (
            "only a mark and a date",
            "x 2026-01-02  ",
            "",
            "x 2026-01-02",
        ),
    ];

    #[test]
    fn a_task_is_named_by_its_plain_words_else_its_tags_else_its_line() {
        for (name, raw, plain, named) in TEXTS {
            let line = Line::parse(raw);
            let text = String::from_utf8_lossy(&line.text()).into_owned();
            assert_eq!(text, plain, "{name}");
            assert_eq!(TaskWords::of(&line).lossy(), named, "{name}");
        }
    }

    fn tw(text: &[u8]) -> TaskWords {
        TaskWords::of(&Line::parse(text))
    }

    fn n(typed: &str) -> Name {
        let place = Some(Place::Read(Nr::new(4).unwrap()));
        Name::new(typed.to_owned(), Source::Todo, place)
    }

    fn of(typed: &str, of: Of) -> Msg {
        n(typed).of(of)
    }

    fn screen(screen: Screen) -> Msg {
        Clause::Screen(screen).into()
    }

    fn failed(what: Failed) -> Msg {
        screen(Screen::Failed(
            what,
            Fail::of(&std::io::Error::other("why")),
        ))
    }

    fn blocker() -> Vec<Blocker> {
        vec![Blocker(n("2"), tw(b"write"))]
    }

    fn run(after: After) -> Hint {
        Hint::Run(call(Verb::Do, n("3").called(), after))
    }

    fn call(verb: Verb, name: Name, after: After) -> Call {
        Call::test(verb, vec![name], after)
    }

    fn alone(verb: Verb, name: &str) -> Call {
        call(verb, n(name).alone(), After::None)
    }

    fn due(text: &[u8]) -> Token {
        Token {
            key: b"due".to_vec(),
            text: text.to_vec(),
        }
    }

    fn file(source: Source, name: &str) -> File {
        File {
            source,
            name: name.into(),
        }
    }

    /// Rows of [`each_clause_says_its_words`], part 1.
    fn rows_1() -> Vec<(Msg, &'static str)> {
        let no_longer = Of::Waits(Waits::NoLonger, vec![n("2"), n("3")], None);
        vec![
            (of("1", Of::Fixed(Fixed::Deleted)), "1 deleted"),
            (of("1", Of::Started(Some("a1".into()))), "1 started by a1"),
            (of("1", Of::Started(None)), "1 started"),
            (
                of("1", Of::StartedBy("a1".into(), tw(b"t"))),
                "1 started by a1: t",
            ),
            (of("1", Of::Resumed(tw(b"t"))), "1 resumed: t"),
            (
                of("1", Of::Done(false, tw(b"+proj id:k"))),
                "1 done: +proj id:k",
            ),
            (
                of("1", Of::StartsOn("2026-01-02".into())),
                "1 starts on 2026-01-02",
            ),
            (of("1", Of::Done(true, tw(b"t"))), "1 won't do: t"),
            (of("1", Of::Due(day())), "1 due 2026-01-02"),
            (
                of("1", Of::Waits(Waits::Does, vec![n("2")], None)),
                "1 waits for 2",
            ),
            (of("1", no_longer), "1 no longer waits for 2, 3"),
            (
                of("1", Of::Stopped(vec![n("2")], Some(b"a1".to_vec()))),
                "1 stopped: waits for 2 (was claimed by a1)",
            ),
            (
                of("1", Of::Stopped(Vec::new(), Some(b"a1".to_vec()))),
                "1 stopped (was claimed by a1)",
            ),
            (
                of("1", Of::BlockedBy(blocker(), false))
                    .with(Hint::Words(Words::OwnBlocked)),
                "1 is blocked by 2 (write); work on the \
             blocker or stop the claim",
            ),
            (of("1", Of::Line(b"(A) t".to_vec())), "1 (A) t"),
            (of("1", Of::HasNoTerm(b"a b".to_vec())), "1 has no \"a b\""),
            (
                of("1", Of::Reset(b"due:1".to_vec(), due(b"due:2"))),
                "1 due:1 is now due:2",
            ),
            (
                of("1", Of::IsId("k3".into(), true)),
                "1 is id:k3 (unchanged)",
            ),
            (
                of(
                    "1",
                    Of::Reopened(Some(n("5")), Some(Back::To(b"a1".to_vec()))),
                ),
                "1 reopened as 5; back to a1",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 2.
    fn rows_2() -> Vec<(Msg, &'static str)> {
        vec![
            (
                of("1", Of::Reopened(None, Some(Back::NowYours))),
                "1 reopened; now yours",
            ),
            (
                of("1", Of::Pass(Pass::AlreadyDue, Some(day())))
                    .with(run(After::First)),
                "1 is already due 2026-01-02; use lsty do 3 first",
            ),
            (
                of("1", Of::Reprioritized(Priority::A, Priority::A)),
                "1 re-prioritized from (A) to (A)",
            ),
            (
                of("1", Of::Added(Added::Named, Some("k3".into()), tw(b"t"))),
                "1 already there, now id:k3: t",
            ),
            (
                of("1", Of::Added(Added::Added, None, tw(b"t"))),
                "1 added: t",
            ),
            (
                of("1", Of::NextAdded(tw(b"t"), "due 2026-01-02".into())),
                "1 next: t (due 2026-01-02)",
            ),
            (
                of("1", Of::Claim(Phrase::Was, b"a1"[..].into(), true, None)),
                "1 was claimed by a1; now yours",
            ),
            (
                of(
                    "1",
                    Of::Claim(
                        Phrase::Is,
                        b"a1"[..].into(),
                        false,
                        Some("t0".into()),
                    ),
                )
                .with(Hint::Words(Words::Claimed)),
                "1 is claimed by a1 since t0; pick another task with lsty \
             next; pass --takeover only when told to",
            ),
            (
                Clause::Moved {
                    first: n("1"),
                    second: Some(n("2")),
                    back: true,
                }
                .into(),
                "1 moved back from 2",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 3.
    fn rows_3() -> Vec<(Msg, &'static str)> {
        vec![
            (
                Clause::Moved {
                    first: n("1"),
                    second: None,
                    back: false,
                }
                .into(),
                "1 moved",
            ),
            (
                Clause::Archived(
                    file(Source::Done, "done.txt"),
                    Some(n("done:3")),
                )
                .into(),
                "archived to done.txt as done:3",
            ),
            (
                of("1", Of::Fixed(Fixed::Deleted))
                    .with(Clause::Unblocked(vec![n("2"), n("3")])),
                "1 deleted; unblocked 2, 3",
            ),
            (
                Clause::Cycle(vec![n("1"), n("2"), n("1")], true).into(),
                "1 → 2 → 1 is a dependency cycle",
            ),
            (
                Clause::Blocked(n("1"), blocker(), false).into(),
                "task 1 is blocked by 2 (write)",
            ),
            (
                Clause::Mismatch(n("1"), b"a".to_vec(), b"b".to_vec()).into(),
                "task 1 is \"a\", expected \"b\"",
            ),
            (
                Clause::Twins("k".into(), 2, vec![n("3")]).into(),
                "id:k is on 2 lines, also on 3",
            ),
            (
                Clause::Twins("k".into(), 2, vec![]).into(),
                "id:k is on 2 lines",
            ),
            (
                Clause::IdInBoth(
                    "k".into(),
                    file(Source::Todo, "todo.txt"),
                    file(Source::Done, "done.txt"),
                )
                .into(),
                "id:k is in todo.txt and done.txt; using the todo.txt copy",
            ),
            (
                Clause::Unrestored(vec![losses(("k", 0, 1), &[])]).into(),
                "a dependent of k changed since; dep:k not restored",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 4.
    fn rows_4() -> Vec<(Msg, &'static str)> {
        vec![
            (
                of("1", Of::NotDates(vec![b"due:x".to_vec()])),
                "1 has due:x, which is not a date",
            ),
            (
                Count::Pasted(3, 1, 0).into(),
                "pasted 3 tasks (1 task moved)",
            ),
            (Count::Pasted(2, 2, 0).into(), "moved 2 tasks"),
            (
                Count::Tasks(1, Tasks::Passed(Pass::AlreadyDone)).into(),
                "1 task already done",
            ),
            (
                Clause::NothingReady(vec![
                    (2, Skip::Blocked),
                    (0, Skip::Later),
                ])
                .into(),
                "nothing ready (2 tasks blocked)",
            ),
            (
                Hint::Blocked(Some(Box::new(run(After::IgnoreBlocked))))
                    .into(),
                "finish what it waits for first, or use lsty do 3 \
             --ignore-blocked",
            ),
            (
                Hint::Undep(n("1"), vec![n("2"), n("3")]).into(),
                "use lsty undep 1 on 2 3 first",
            ),
            (
                Hint::StartFirst(alone(Verb::Start, "1")).into(),
                "start it first: lsty start 1",
            ),
            (
                Hint::ById(ById::Use(
                    Verb::Do,
                    "k3".into(),
                    Guard(b"t".into()),
                    Given::default(),
                ))
                .into(),
                "use id: — lsty do k3 --expect 't'",
            ),
            (Words::Help.into(), "run \"lsty help\""),
            (Fixed::NothingChanged.into(), "nothing changed"),
            (Clause::NoTask("id:k".into()).into(), "no task id:k"),
            (
                Msg::from(Clause::Way(Way::Undo, true))
                    .with(Clause::Of(n("1"), Of::Fixed(Fixed::Stopped)))
                    .with(Clause::Tail(
                        Before::Discard,
                        Hint::Words(Words::Dd),
                    )),
                "undid: 1 stopped — use <C-g>, then dd to delete",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 5.
    fn rows_5() -> Vec<(Msg, &'static str)> {
        vec![
            (
                Msg::from(Clause::Way(Way::Redo, false))
                    .with(Clause::Said(Fixed::ListChanged)),
                "can't redo: the list changed — look again",
            ),
            (Clause::Way(Way::Redo, true).into(), "redid"),
            (Clause::Logged("as typed".into()).into(), "as typed"),
            (screen(Screen::Notice(Notice::NoUndo)), "nothing to undo"),
            (
                screen(Screen::Busy("todo.txt".into())),
                "todo.txt is busy (locked by another writer) — nothing \
             changed, try again",
            ),
            (
                screen(Screen::Archived(
                    Shown::Words("t".into()),
                    Reach::Key(Before::Esc(1)),
                )),
                "t is archived — <Esc>, then x reopens it",
            ),
            (
                screen(Screen::Closed(
                    Shown::Done(Nr::new(3).unwrap()),
                    Reach::Rows(Before::Esc(1), vec![4]),
                )),
                "done:3 is done — <Esc>, then :reopen 4 reopens it",
            ),
            (
                screen(Screen::AllDone(Reach::Key(Before::EscGv))),
                "all are done — <Esc>gv, then x reopens them",
            ),
            (screen(Screen::AllDone(Reach::Away)), "all are done"),
            (screen(Screen::Opened("a.md".into())), "opened a.md"),
            (
                screen(Screen::Set("wrap=on".into(), None)),
                "wrap=on for this session",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 11.
    fn rows_11() -> Vec<(Msg, &'static str)> {
        vec![
            (
                screen(Screen::NoId(
                    Shown::Line(Nr::new(3).unwrap()),
                    Reach::Key(Before::Esc(1)),
                )),
                "line 3 is archived and has no id — <Esc>, then x reopens \
                 it first",
            ),
            (
                screen(Screen::IdFindsNone(
                    Shown::Row(1),
                    Reach::Key(Before::EscGv),
                )),
                "1 is archived and its id finds no single task — <Esc>gv, \
                 then x reopens it first",
            ),
            (
                screen(Screen::Emptied(
                    vec![Shown::Row(1)],
                    Reach::Key(Before::EscGv),
                )),
                "1 has nothing to reopen — <Esc>gv, then dd deletes it",
            ),
            (
                screen(Screen::Emptied(
                    vec![Shown::Id("k".into()), Shown::Row(2)],
                    Reach::Rows(Before::Esc(0), vec![1, 2]),
                )),
                "id:k, 2 have nothing to reopen — :del 1,2 deletes them",
            ),
            (
                screen(Screen::Sorted("due".into(), Before::Esc(1))),
                "sorted by due — <Esc>, then :sort manual for manual order",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 6.
    fn rows_6() -> Vec<(Msg, &'static str)> {
        vec![
            (
                of(
                    "1",
                    Of::FirstCounts(vec![First {
                        tag: due(b"due:1"),
                        was: None,
                    }]),
                ),
                "1 already has due:1; the first one counts",
            ),
            (
                Clause::TakesNoTasks("sort".into()).into(),
                "sort takes no selected tasks",
            ),
            (
                screen(Screen::Theme("dark".into(), Some("c.toml".into()))),
                "theme dark saved to c.toml",
            ),
            (
                screen(Screen::Sticky),
                "hides at the next key or in 2 seconds",
            ),
            (screen(Screen::Links(1)), "this task has 1 link"),
            (screen(Screen::Links(2)), "this task has 2 links"),
            (failed(Failed::Open("a.md".into())), "can't open a.md: why"),
            (failed(Failed::SaveTheme), "can't save the theme: why"),
            (failed(Failed::SaveSession), "can't save session state: why"),
            (failed(Failed::Save("a,b".into())), "can't save a,b: why"),
            (failed(Failed::Editor), "editor exited: why"),
            (
                failed(Failed::Watch("todo.txt".into())),
                "can't watch todo.txt: why; reloading every minute",
            ),
            (
                screen(Screen::Warning(
                    SetIn::File("c.toml".into()),
                    Invalid::Renamed("wrap".into(), "list_lines").into(),
                    None,
                )),
                "c.toml: wrap is now list_lines",
            ),
            (
                screen(Screen::Warning(
                    SetIn::File("c".into()),
                    Invalid::Renamed("wrap".into(), "list_lines").into(),
                    Some((1, 2)),
                )),
                "c: wrap is now list_lines (1 of 2)",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 9: the steps that show
    /// a task no row shows.
    fn rows_9() -> Vec<(Msg, &'static str)> {
        let show = |keys, gc, switches: &[Hidden]| {
            Show::new(keys, gc, switches.to_vec())
        };
        let hidden = |show| screen(Screen::Hidden(show));
        let two = Nr::new(2).unwrap();
        let shows = |show| Screen::Shows(show, Shown::Line(two));
        let all = &[Hidden::Done, Hidden::Later, Hidden::Blocked];
        vec![
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Screen(
                    Screen::Hidden(show(Before::Esc(0), false, &[])),
                )),
                "1 is done, not shown — gc shows it",
            ),
            (
                hidden(show(Before::Esc(0), true, &[Hidden::Done])),
                ", not shown — gc and the Done switch in [5] Filters show it",
            ),
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Screen(shows(
                    show(Before::Esc(0), false, &[]),
                ))),
                "1 is done — gc shows line 2",
            ),
            (
                screen(shows(show(Before::Esc(0), false, &[Hidden::Later]))),
                " — the Later switch in [5] Filters shows line 2",
            ),
            (
                screen(shows(show(
                    Before::Esc(0),
                    false,
                    &[Hidden::Later, Hidden::Blocked],
                ))),
                " — the Later and Blocked switches in [5] Filters show \
                 line 2",
            ),
            (
                screen(shows(show(Before::Esc(1), true, all))),
                " — <Esc>, then gc and the Done, Later and Blocked switches \
                 in [5] Filters show line 2",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 7: an id put in place
    /// of one that does not find its task.
    fn rows_7() -> Vec<(Msg, &'static str)> {
        vec![
            (
                Hint::ById(ById::Call(
                    "k3".into(),
                    "append".into(),
                    vec!["a\tb".into()],
                ))
                .into(),
                "use id:k3 — lsty append id:k3 \"$(printf 'a\\011b')\"",
            ),
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Screen(
                    Screen::NewId(Shown::Row(2), Before::Esc(0)),
                )),
                "1 is done — :id 2 gives one a new id",
            ),
            (
                of("1", Of::IsNowId("vpa1".into(), "old/key".into()))
                    .with(Clause::Followed(vec![n("2")], "vpa1".into()))
                    .with(Clause::Followed(
                        vec![Name::new("done:1".into(), Source::Done, None)],
                        "vpa1".into(),
                    )),
                "1 is now id:vpa1 (was id:old/key); 2 now waits for id:vpa1; \
                 done:1 now links to id:vpa1",
            ),
            (
                Clause::Followed(vec![n("2"), n("3")], "k".into()).into(),
                "2, 3 now wait for id:k",
            ),
            (
                Hint::RenewId(n("1"), Guard(b"Fix".into())).into(),
                "use lsty id 1 --expect 'Fix' to give it a new id",
            ),
            (
                Hint::NowOn("k".into(), vec![n("1"), n("done:2")]).into(),
                "id:k is now on 1, done:2",
            ),
            (
                Clause::Pending(vec!["todo.txt".into()], Settle::Finished)
                    .into(),
                "finished the write that stopped: todo.txt",
            ),
            (
                Clause::Pending(
                    vec!["todo.txt".into(), "done.txt".into()],
                    Settle::Changed,
                )
                .into(),
                "did not finish the write that stopped: todo.txt, done.txt \
                 changed since",
            ),
        ]
    }

    /// Rows of [`each_clause_says_its_words`], part 10: the keys a command
    /// comes after, before each hint that is one.
    fn rows_10() -> Vec<(Msg, &'static str)> {
        vec![
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Screen(
                    Screen::RenewId(Shown::Row(2), Before::Discard),
                )),
                "1 is done — <C-g>, then :id 2 gives it a new id",
            ),
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Tail(
                    Before::Esc(2),
                    Hint::Undep(n("1"), vec![n("2")]),
                )),
                "1 is done — use <Esc><Esc>, then lsty undep 1 on 2 first",
            ),
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Hint(
                    Before::EscGv,
                    Hint::StartFirst(alone(Verb::Start, "1")),
                )),
                "1 is done; start it first: <Esc>gv, then lsty start 1",
            ),
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Tail(
                    Before::Esc(1),
                    Hint::Words(Words::Addm),
                )),
                "1 is done — use <Esc>, then lsty addm for several tasks",
            ),
            (
                of("1", Of::Fixed(Fixed::IsDone)).with(Clause::Tail(
                    Before::Esc(1),
                    Hint::Usage("pri REF PRI"),
                )),
                "1 is done — usage: lsty pri REF PRI",
            ),
        ]
    }

    fn losses(
        (id, gone, lost): (&str, usize, usize),
        changed: &[&str],
    ) -> Losses {
        Losses {
            id: id.into(),
            gone,
            lost,
            changed: changed.iter().map(|r| n(r)).collect(),
            ..Losses::default()
        }
    }

    /// Rows of [`each_clause_says_its_words`], part 8: a write that stopped.
    fn rows_8() -> Vec<(Msg, &'static str)> {
        let mut looped = ["k", "m"].map(|id| losses((id, 0, 0), &[]));
        looped[0].changed = vec![n("5")];
        looped[0].path = ["2", "3", "2"].map(n).to_vec();
        looped[0].looped = ["4", "6"].map(n).to_vec();
        looped[1].looped = vec![n("2")];
        vec![
            (
                Clause::Unrestored(vec![losses(("k", 1, 0), &[])]).into(),
                "a dependent of k is gone",
            ),
            (
                Clause::Unrestored(vec![
                    losses(("k", 2, 2), &["2", "3"]),
                    losses(("m", 0, 0), &["4"]),
                    losses(("p", 1, 0), &[]),
                ])
                .into(),
                "2 dependents of k are gone; 2 dependents of k changed \
                 since; 2, 3 changed since; dep:k not restored; 4 changed \
                 since; dep:m not restored; a dependent of p is gone",
            ),
            (
                Clause::Unrestored(looped.to_vec()).into(),
                "5 changed since; 2 → 3 → 2 would be a dependency cycle; \
                 4, 6 would be on one too; dep:k not restored; 2 would be on \
                 one too; dep:m not restored",
            ),
            (
                Clause::Pending(vec!["todo.txt".into()], Settle::Failed)
                    .into(),
                "did not finish the write that stopped: todo.txt",
            ),
            (
                Clause::Stopped(
                    vec!["done.txt".into()],
                    vec!["todo.txt".into()],
                )
                .into(),
                "done.txt was written, todo.txt was not",
            ),
            (
                Clause::Stopped(
                    vec!["todo.txt".into()],
                    vec!["done.txt".into(), "report.txt".into()],
                )
                .into(),
                "todo.txt was written, done.txt and report.txt were not",
            ),
            (
                Clause::Stopped(
                    vec!["todo.txt".into(), "done.txt".into()],
                    vec!["report.txt".into()],
                )
                .into(),
                "todo.txt and done.txt were written, report.txt was not",
            ),
            (Words::NextWrite.into(), "the next write finishes it"),
        ]
    }

    /// Each kind of clause by the bytes the command line prints for it,
    /// clauses set apart as one message sets them, messages as the TUI
    /// shows them, and the words of the status line.
    #[test]
    fn each_clause_says_its_words() {
        let table = [
            rows_1(),
            rows_2(),
            rows_3(),
            rows_4(),
            rows_5(),
            rows_6(),
            rows_7(),
            rows_8(),
            rows_9(),
            rows_10(),
            rows_11(),
        ]
        .concat();
        for (mut msg, want) in table {
            assert_eq!(String::from_utf8_lossy(&msg.cli()), want, "{msg:?}");
            // each name it says is one a write that moves names reaches
            let said = std::cell::Cell::new(0);
            let lsty = &crate::errs::Lsty::TUI;
            let count = |_: &Name, _: &mut Vec<u8>| said.set(said.get() + 1);
            render_all(&[msg.clone()], count, lsty, false);
            assert!(msg.names_mut().len() >= said.get(), "{want}");
        }
        // The TUI's names and `:` in place of `lsty `; a selection leaves
        // out a call's targets, and a message for one task alone.
        let called = call(Verb::Do, n("2").called(), After::None);
        let alone = alone(Verb::Del, "2");
        let said = of("1", Of::Fixed(Fixed::Deleted));
        let msgs = [said, Hint::Run(called).into(), Hint::Run(alone).into()];
        let row = |_: &Name, out: &mut Vec<u8>| out.push(b'9');
        let shown = |sel| {
            String::from_utf8(render_all(
                &msgs,
                row,
                &crate::errs::Lsty::TUI,
                sel,
            ))
        };
        assert_eq!(shown(false).unwrap(), "9 deleted; use :do 9; use :del 9");
        assert_eq!(shown(true).unwrap(), "9 deleted; use :do");
        let status = [
            Status::Deleted("todo.txt".into()),
            Status::LastRead("todo.txt".into()),
            Status::Copies(1),
            Status::Copies(2),
            Status::Blocks("B".into()),
        ];
        assert_eq!(
            status.map(|s| s.words()),
            [
                "todo.txt deleted",
                "todo.txt is busy; showing the last state read",
                "sync conflict copy",
                "2 sync conflict copies",
                "blocks B",
            ]
        );
    }
}

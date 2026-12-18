use super::{
    Actor, AddParams, IdChoice, Outcome, Place, Target, add,
    ifabsent::OpenWords,
    test_util::{Sequence, clock_at, folder, said, snapshot, strings},
    tx::Tx,
};
use crate::{
    errs::{Code, Error, Field, Source},
    todotxt::Line,
};

/// One case: the files, the clock, the actor, the calls, and what the
/// last call and the file must show.
struct Case {
    label: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    now: &'static str,
    agent: &'static str,
    calls: &'static [&'static [&'static str]],
    id: Id,
    want: &'static str,
    no_op: bool,
    messages: &'static [&'static str],
    tasks: &'static [u32],
    changed: &'static [u32],
    /// The messages that report a change, when the case says.
    reports: Option<&'static [usize]>,
}

#[derive(Clone, Copy)]
enum Id {
    Implied,
    Random,
    Chosen(&'static str),
}

const NOW: &str = "2026-09-29T0900Z";

const BASE: Case = Case {
    label: "",
    todo: "",
    done: None,
    now: NOW,
    agent: "",
    calls: &[],
    id: Id::Implied,
    want: "",
    no_op: false,
    messages: &[],
    tasks: &[],
    changed: &[],
    reports: None,
};

fn params(texts: &[&str], id: Id) -> AddParams {
    AddParams {
        texts: strings(texts),
        if_absent: true,
        id: match id {
            Id::Implied => IdChoice::Implied,
            Id::Random => IdChoice::Random,
            Id::Chosen(c) => {
                IdChoice::Chosen(crate::todotxt::Id::new(c).expect("an id"))
            }
        },
        ..AddParams::default()
    }
}

fn run_calls(
    c: &Case,
    params_of: impl Fn(&[&str]) -> AddParams,
) -> (String, Result<Outcome, Error>) {
    let mut dir = folder(c.todo, c.done);
    dir.clock = clock_at(c.now);
    let ids = Sequence::letters();
    let mut env = dir.env();
    env.ids = &ids;
    env.actor = Actor::named(c.agent).expect("actor");
    let mut last = None;
    for texts in c.calls {
        let result = add(&env, &params_of(texts));
        let failed = result.is_err();
        last = Some(result);
        if failed {
            break;
        }
    }
    let result = last.unwrap_or_else(|| {
        Err(Error::new(Code::Usage, crate::errs::Refusal::NoFreeId))
    });
    (dir.todo(), result)
}

fn nrs(out: &Outcome, ids: &[crate::list::TaskId]) -> Vec<u32> {
    ids.iter()
        .filter_map(|id| out.after().task(*id))
        .map(|task| task.nr().get())
        .collect()
}

fn check(c: &Case) {
    let (file, result) = run_calls(c, |t| params(t, c.id));
    let out = result.unwrap_or_else(|e| panic!("{}: {e:?}", c.label));
    assert_eq!(file, c.want, "{}", c.label);
    assert_eq!(out.no_op(), c.no_op, "{}", c.label);
    assert_eq!(out.messages(), said(c.messages), "{}", c.label);
    if let Some(reports) = c.reports {
        assert_eq!(out.reports(), reports, "{}", c.label);
    }
    assert_eq!(nrs(&out, out.tasks()), c.tasks, "{}", c.label);
    assert_eq!(nrs(&out, out.changed()), c.changed, "{}", c.label);
}

const CASES: &[Case] = &[
    Case {
        label: "already there",
        todo: "2026-09-20 Buy milk\n",
        calls: &[&["Buy milk"]],
        want: "2026-09-20 Buy milk\n",
        no_op: true,
        messages: &["1 already there: Buy milk"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "priority not compared",
        todo: "(A) 2026-09-20 Buy milk\n",
        calls: &[&["(B) Buy milk"]],
        want: "(A) 2026-09-20 Buy milk\n",
        no_op: true,
        messages: &["1 already there: Buy milk"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "whitespace collapsed",
        todo: "Buy  milk\n",
        calls: &[&["Buy milk"]],
        want: "Buy  milk\n",
        no_op: true,
        messages: &["1 already there: Buy milk"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "case counts",
        todo: "Buy Milk\n",
        calls: &[&["Buy milk"]],
        want: "Buy Milk\n2026-09-29 Buy milk id:aaaa\n",
        messages: &["2 added as id:aaaa: Buy milk"],
        tasks: &[2],
        ..BASE
    },
    Case {
        label: "done task",
        todo: "x 2026-09-28 Buy milk\n",
        calls: &[&["Buy milk"]],
        want: "x 2026-09-28 Buy milk\n2026-09-29 Buy milk id:aaaa\n",
        messages: &["2 added as id:aaaa: Buy milk"],
        tasks: &[2],
        ..BASE
    },
    Case {
        label: "archived task",
        done: Some("x 2026-09-28 Buy milk\n"),
        calls: &[&["Buy milk"]],
        want: "2026-09-29 Buy milk id:aaaa\n",
        messages: &["1 added as id:aaaa: Buy milk"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "other due date",
        todo: "Pay rent due:2026-10-01\n",
        calls: &[&["Pay rent due:2026-11-01"]],
        want: "Pay rent due:2026-10-01\n\
               2026-09-29 Pay rent due:2026-11-01 id:aaaa\n",
        messages: &["2 added as id:aaaa: Pay rent"],
        tasks: &[2],
        ..BASE
    },
    Case {
        label: "fuzzy date, same day",
        todo: "Pay rent due:2026-10-02\n",
        calls: &[&["Pay rent due:fri"]],
        want: "Pay rent due:2026-10-02\n",
        no_op: true,
        messages: &["1 already there: Pay rent"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "fuzzy date, next day",
        todo: "Pay rent due:2026-10-02\n",
        now: "2026-10-03T0900Z",
        calls: &[&["Pay rent due:fri"]],
        want: "Pay rent due:2026-10-02\n\
               2026-10-03 Pay rent due:2026-10-09 id:aaaa\n",
        messages: &["2 added as id:aaaa: Pay rent"],
        tasks: &[2],
        ..BASE
    },
    Case {
        label: "stamps and links ignored",
        todo: "Buy milk id:k3f9 dep:a started:2026-09-29T0800Z owner:agent1\n",
        calls: &[&["Buy milk"]],
        want: "Buy milk id:k3f9 dep:a started:2026-09-29T0800Z owner:agent1\n",
        no_op: true,
        messages: &["1 already there as id:k3f9: Buy milk"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "ended: is ignored as started: is",
        todo: "Buy milk x ended:2026-09-29T0800Z\n",
        calls: &[&["Buy milk x"]],
        want: "Buy milk x ended:2026-09-29T0800Z\n",
        no_op: true,
        messages: &["1 already there: Buy milk x"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "order and projects count",
        todo: "Buy milk +home\n",
        calls: &[&["Buy milk"], &["Buy +home milk"]],
        want: "Buy milk +home\n2026-09-29 Buy milk id:aaaa\n\
               2026-09-29 Buy +home milk id:bbbb\n",
        messages: &["3 added as id:bbbb: Buy milk"],
        tasks: &[3],
        ..BASE
    },
    Case {
        label: "first match wins",
        todo: "A\nBuy\nBuy\n",
        calls: &[&["Buy"]],
        want: "A\nBuy\nBuy\n",
        no_op: true,
        messages: &["2 already there: Buy"],
        tasks: &[2],
        ..BASE
    },
    Case {
        label: "match by id, whatever the text",
        todo: "Retitled id:parser\n",
        calls: &[&["Write parser"]],
        id: Id::Chosen("parser"),
        want: "Retitled id:parser\n",
        no_op: true,
        messages: &["1 already there as id:parser: Retitled"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "key id given to a text match",
        todo: "Write parser\n",
        calls: &[&["Write parser"]],
        id: Id::Chosen("parser"),
        want: "Write parser id:parser\n",
        messages: &["1 already there, now id:parser: Write parser"],
        tasks: &[1],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "a retry matches by id",
        todo: "Write parser\n",
        calls: &[&["Write parser"], &["Write parser"]],
        id: Id::Chosen("parser"),
        want: "Write parser id:parser\n",
        no_op: true,
        messages: &["1 already there as id:parser: Write parser"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "random id given",
        todo: "Write parser\n",
        calls: &[&["Write parser"]],
        id: Id::Random,
        want: "Write parser id:aaaa\n",
        messages: &["1 already there, now id:aaaa: Write parser"],
        tasks: &[1],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "the same text twice gives one id",
        todo: "Write parser\n",
        calls: &[&["Write parser", "Write parser"]],
        id: Id::Random,
        want: "Write parser id:aaaa\n",
        messages: &[
            "1 already there, now id:aaaa: Write parser",
            "1 already there as id:aaaa: Write parser",
        ],
        tasks: &[1, 1],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "an agent gets an id",
        todo: "Write parser\n",
        agent: "agent1",
        calls: &[&["Write parser"]],
        want: "Write parser id:aaaa\n",
        messages: &["1 already there, now id:aaaa: Write parser"],
        tasks: &[1],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "a random id keeps the old one",
        todo: "Write parser id:x1\n",
        calls: &[&["Write parser"]],
        id: Id::Random,
        want: "Write parser id:x1\n",
        no_op: true,
        messages: &["1 already there as id:x1: Write parser"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "no id wanted keeps an id that finds no task, unsaid",
        todo: "Write parser id:x1\nB id:x1\nC id:old/key\n",
        calls: &[&["Write parser", "C"]],
        want: "Write parser id:x1\nB id:x1\nC id:old/key\n",
        no_op: true,
        messages: &[
            "1 already there: Write parser",
            "3 already there: C",
            "id:x1 is on 2 lines of todo.txt",
        ],
        tasks: &[1, 3],
        ..BASE
    },
    Case {
        label: "a random id renews an id that finds no task",
        todo: "Write parser id:x1\nB id:x1\nC id:old/key\n",
        calls: &[&["Write parser", "C"]],
        id: Id::Random,
        want: "Write parser id:exb0\nB id:x1\nC id:h8wz\n",
        messages: &[
            "1 is now id:exb0 (was id:x1)",
            "3 is now id:h8wz (was id:old/key)",
            "1 already there as id:exb0: Write parser",
            "3 already there as id:h8wz: C",
        ],
        tasks: &[1, 3],
        changed: &[1, 3],
        reports: Some(&[0, 1]),
        ..BASE
    },
    Case {
        label: "a twin that does not lead draws and a dep: stays",
        todo: "X id:x1\nA id:x1\nC dep:x1\n",
        calls: &[&["A"]],
        id: Id::Random,
        want: "X id:x1\nA id:aaaa\nC dep:x1\n",
        messages: &[
            "2 is now id:aaaa (was id:x1)",
            "2 already there as id:aaaa: A",
        ],
        tasks: &[2],
        changed: &[2],
        ..BASE
    },
    Case {
        label: "an agent on a line with an id lsty may not write",
        todo: "A id:old/key\n",
        agent: "agent1",
        calls: &[&["A"]],
        want: "A id:h8wz\n",
        messages: &[
            "1 is now id:h8wz (was id:old/key)",
            "1 already there as id:h8wz: A",
        ],
        tasks: &[1],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "a twin that leads renews and its dep: follows",
        todo: "A id:x1\nB id:x1\nC dep:x1\n",
        calls: &[&["A", "A"]],
        id: Id::Random,
        want: "A id:exb0\nB id:x1\nC dep:exb0\n",
        messages: &[
            "1 is now id:exb0 (was id:x1); 3 now waits for id:exb0",
            "1 already there as id:exb0: A",
            "1 already there as id:exb0: A",
        ],
        tasks: &[1, 1],
        changed: &[1, 3],
        ..BASE
    },
    Case {
        label: "a typed id replaces an id that finds no task",
        todo: "A id:old/key\n",
        calls: &[&["A"]],
        id: Id::Chosen("kk"),
        want: "A id:kk\n",
        messages: &[
            "1 is now id:kk (was id:old/key)",
            "1 already there as id:kk: A",
        ],
        tasks: &[1],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "a drawn id avoids an id typed on an earlier text",
        todo: "X id:x1\nA id:x1\n",
        calls: &[&["Other id:aaaa", "A"]],
        id: Id::Random,
        want: "X id:x1\nA id:bbbb\n2026-09-29 Other id:aaaa\n",
        messages: &[
            "2 is now id:bbbb (was id:x1)",
            "3 added as id:aaaa: Other",
            "2 already there as id:bbbb: A",
        ],
        tasks: &[3, 2],
        changed: &[2],
        ..BASE
    },
    Case {
        label: "id in the text",
        todo: "Other id:parser\n",
        calls: &[&["Write parser id:parser"]],
        want: "Other id:parser\n",
        no_op: true,
        messages: &["1 already there as id:parser: Other"],
        tasks: &[1],
        ..BASE
    },
    Case {
        label: "some texts match",
        todo: "A\n",
        calls: &[&["A", "B"]],
        want: "A\n2026-09-29 B id:aaaa\n",
        messages: &["1 already there: A", "2 added as id:aaaa: B"],
        tasks: &[1, 2],
        ..BASE
    },
    Case {
        label: "the same text twice",
        calls: &[&["A", "A"]],
        want: "2026-09-29 A id:aaaa\n",
        messages: &["1 added as id:aaaa: A", "1 already there as id:aaaa: A"],
        tasks: &[1, 1],
        ..BASE
    },
    Case {
        label: "matched by id and added",
        todo: "A2 id:a\n",
        calls: &[&["A id:a", "B id:b"]],
        want: "A2 id:a\n2026-09-29 B id:b\n",
        messages: &["1 already there as id:a: A2", "2 added as id:b: B"],
        tasks: &[1, 2],
        ..BASE
    },
    Case {
        label: "a random id avoids an id typed in a later text",
        todo: "Write parser\n",
        calls: &[&["Write parser", "Other id:aaaa"]],
        id: Id::Random,
        want: "Write parser id:bbbb\n2026-09-29 Other id:aaaa\n",
        messages: &[
            "1 already there, now id:bbbb: Write parser",
            "2 added as id:aaaa: Other",
        ],
        tasks: &[1, 2],
        changed: &[1],
        ..BASE
    },
    Case {
        label: "every text matches",
        todo: "A\nB\n",
        calls: &[&["A", "B"]],
        want: "A\nB\n",
        no_op: true,
        messages: &["1 already there: A", "2 already there: B"],
        tasks: &[1, 2],
        ..BASE
    },
    Case {
        label: "a done row of the words is not found once the table is built",
        todo: "x 2026-09-28 A\nA\n",
        calls: &[&["Q", "A"]],
        want: "x 2026-09-28 A\nA\n2026-09-29 Q id:aaaa\n",
        messages: &["3 added as id:aaaa: Q", "2 already there: A"],
        tasks: &[3, 2],
        ..BASE
    },
    Case {
        label: "a text the add inserted is found by the texts after it",
        calls: &[&["A", "B", "A", "B", "C"]],
        want: "2026-09-29 A id:aaaa\n2026-09-29 B id:bbbb\n2026-09-29 C id:cccc\n",
        messages: &[
            "1 added as id:aaaa: A",
            "2 added as id:bbbb: B",
            "1 already there as id:aaaa: A",
            "2 already there as id:bbbb: B",
            "3 added as id:cccc: C",
        ],
        tasks: &[1, 2, 1, 2, 3],
        ..BASE
    },
];

#[test]
fn if_absent_cases() {
    for case in CASES {
        check(case);
    }
}

#[test]
fn a_match_changes_nothing_next_to_an_anchor() {
    let case = Case {
        todo: "A\nB\n",
        calls: &[&["B"]],
        ..BASE
    };
    let (file, result) = run_calls(&case, |t| AddParams {
        place: Place::After(Target::todo(1)),
        ..params(t, Id::Implied)
    });
    let out = result.expect("add");
    assert_eq!(file, "A\nB\n");
    assert!(out.no_op());
    assert_eq!(out.messages(), said(&["2 already there: B"]));
    assert_eq!(nrs(&out, out.tasks()), [2]);
}

#[test]
fn a_match_reports_the_task_before_too() {
    let case = Case {
        todo: "Write parser id:x1\n",
        calls: &[&["Write parser"]],
        ..BASE
    };
    let (_, result) = run_calls(&case, |t| params(t, Id::Implied));
    let out = result.expect("add");
    let before: Vec<u32> = out.tasks_before().map(|i| i.nr().get()).collect();
    assert_eq!(before, [1]);
}

/// The file, the call, the id, and the code, the holder (its file and
/// line) and the task's id the error shows.
struct Refusal {
    label: &'static str,
    todo: &'static str,
    done: Option<&'static str>,
    texts: &'static [&'static str],
    id: Id,
    code: Code,
    holder: &'static str,
    /// The line of the task the error names, and the id that finds it.
    task: &'static str,
}

const REFUSALS: &[Refusal] = &[
    Refusal {
        label: "a done task holds the id",
        todo: "x 2026-09-28 W id:parser\n",
        done: None,
        texts: &["W"],
        id: Id::Chosen("parser"),
        code: Code::IdTaken,
        holder: "todo:1",
        task: "2",
    },
    Refusal {
        label: "a done task's id wins over an open text match",
        todo: "x 2026-09-28 W id:parser\nW id:x1\n",
        done: None,
        texts: &["W"],
        id: Id::Chosen("parser"),
        code: Code::IdTaken,
        holder: "todo:1",
        task: "3",
    },
    Refusal {
        label: "the done file holds the id",
        todo: "",
        done: Some("x 2026-09-28 W id:parser\n"),
        texts: &["W"],
        id: Id::Chosen("parser"),
        code: Code::IdTaken,
        holder: "done:1",
        task: "1",
    },
    Refusal {
        label: "the done file holds the key, an open line at its place",
        todo: "V\n",
        done: Some("x 2026-09-28 W id:parser\n"),
        texts: &["W id:parser"],
        id: Id::Implied,
        code: Code::IdTaken,
        holder: "done:1",
        task: "2",
    },
    Refusal {
        label: "another id on the match",
        todo: "Write parser id:x1\n",
        done: None,
        texts: &["Write parser"],
        id: Id::Chosen("parser"),
        code: Code::WrongState,
        holder: "",
        task: "1 id:x1",
    },
    Refusal {
        label: "the id typed again as the one two lines share",
        todo: "A id:x1\nB id:x1\n",
        done: None,
        texts: &["A id:x1"],
        id: Id::Implied,
        code: Code::IdTaken,
        holder: "todo:2",
        task: "1",
    },
    Refusal {
        label: "another id on a line staged earlier in the call",
        todo: "",
        done: None,
        texts: &["W id:a", "W id:b"],
        id: Id::Implied,
        code: Code::WrongState,
        holder: "",
        task: "1",
    },
    Refusal {
        label: "the text is checked first",
        todo: "Buy\n",
        done: None,
        texts: &["x Buy"],
        id: Id::Implied,
        code: Code::InvalidValue,
        holder: "",
        task: "",
    },
];

/// The name of the file of `source`, as a holder's text shows it.
fn file(source: Source) -> &'static str {
    match source {
        Source::Todo => "todo",
        Source::Done => "done",
    }
}

#[test]
fn if_absent_refusals() {
    for r in REFUSALS {
        let mut dir = folder(r.todo, r.done);
        dir.clock = clock_at(NOW);
        let env = dir.env();
        let err = add(&env, &params(r.texts, r.id)).expect_err(r.label);
        assert_eq!(err.code(), r.code, "{}", r.label);
        assert_eq!(dir.todo(), r.todo, "{}", r.label);
        if !r.holder.is_empty() {
            let holder = match err.field("holder") {
                Some(Field::Ref(h)) => {
                    format!("{}:{}", file(h.source), h.nr.get())
                }
                _ => String::new(),
            };
            assert_eq!(holder, r.holder, "{}", r.label);
        }
        let task = err.task().map_or_else(String::new, |task| {
            let id = task.id.as_deref().map(|id| format!(" id:{id}"));
            format!("{}{}", task.nr.get(), id.unwrap_or_default())
        });
        assert_eq!(task, r.task, "{}", r.label);
        assert_eq!(err.field("state").is_some(), r.code == Code::WrongState);
    }
}

/// The first open row of the words wins among the rows an add inserts too:
/// `A id:k` is refused for the done task's id, but is a row of the add that
/// the texts after it find, at its place in the list.
#[test]
fn the_first_row_of_the_words_wins_among_rows_the_add_inserts() {
    // (place, the code the last text meets)
    let rows = [(Place::End, Code::IdTaken), (Place::Top, Code::WrongState)];
    for (place, want) in rows {
        let mut dir = folder("A\n", Some("x 2026-09-01 D id:k\n"));
        dir.clock = clock_at(NOW);
        let add_params = AddParams {
            place,
            ..params(&["Q", "R", "A id:k", "A id:j"], Id::Implied)
        };
        let err = add(&dir.env(), &add_params).expect_err("refused");
        assert_eq!(err.code(), want);
        assert_eq!(dir.todo(), "A\n");
    }
}

/// A row the table holds for the hash of a text's words is checked: a row
/// of other words that the hash fits is passed over, and the rows are
/// walked for the text.
#[test]
fn a_row_of_other_words_the_hash_finds_is_passed_over() {
    let todo = b"A\nB\n";
    let tx = Tx::new(snapshot(&folder("", None), todo, b""), false);
    let b = Line::parse(b"B");
    assert_eq!(OpenWords::holding(&b, 0).find(&tx, &b), Some(1));
}

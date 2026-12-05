use lsty_core::{query::Query, todotxt::Kind};

use crate::connective::{
    Conn::{self, And, Not, Or},
    Term, cycle, mark, step, terms,
};

/// The active names after each step of `names`, written as in the panel:
/// `a` for a name, in the order they are stepped.
fn walk(names: &str) -> Vec<Term> {
    let mut active = Vec::new();
    for name in names.split(' ') {
        step(&mut active, name.as_bytes());
    }
    active
}

fn of(terms: &[(&str, Conn)]) -> Vec<Term> {
    terms
        .iter()
        .map(|&(name, conn)| Term {
            name: name.into(),
            conn,
        })
        .collect()
}

/// The filter text `active` reads as, each term's query checked to be
/// what its text parses to.
fn text_of(kind: Kind, active: &[Term]) -> String {
    let all: Vec<String> = terms(kind, active)
        .into_iter()
        .map(|(t, q)| {
            assert_eq!(Query::parse(&t).ok(), Some(q), "{t}");
            t
        })
        .collect();
    all.join(" ")
}

fn text(active: &[Term]) -> String {
    text_of(Kind::Context, active)
}

#[test]
fn the_first_name_cycles_off_and_not_off() {
    let steps = [(None, Some(And)), (Some(And), Some(Not)), (Some(Not), None)];
    for (now, next) in steps {
        assert_eq!(cycle(true, now), next, "{now:?}");
    }
}

#[test]
fn a_later_name_cycles_or_and_not_off() {
    let steps = [
        (None, Some(Or)),
        (Some(Or), Some(And)),
        (Some(And), Some(Not)),
        (Some(Not), None),
    ];
    for (now, next) in steps {
        assert_eq!(cycle(false, now), next, "{now:?}");
    }
}

#[test]
fn stepping_adds_a_name_last_and_keeps_its_place_while_it_cycles() {
    let mut active = walk("a b c");
    assert_eq!(active, of(&[("a", And), ("b", Or), ("c", Or)]));
    step(&mut active, b"b");
    assert_eq!(active, of(&[("a", And), ("b", And), ("c", Or)]));
    step(&mut active, b"b");
    assert_eq!(active, of(&[("a", And), ("b", Not), ("c", Or)]));
    step(&mut active, b"d");
    assert_eq!(
        active[3],
        Term {
            name: "d".into(),
            conn: Or
        }
    );
}

#[test]
fn the_text_reads_as_the_filter_typed_by_hand() {
    let mut active = walk("a b c d");
    step(&mut active, b"c");
    step(&mut active, b"d");
    step(&mut active, b"d");
    assert_eq!(active, of(&[("a", And), ("b", Or), ("c", And), ("d", Not)]));
    assert_eq!(text(&active), "@a|@b @c -@d");
}

#[test]
fn an_alternative_after_a_not_widens_what_is_excluded() {
    let active = of(&[("a", Not), ("b", Or)]);
    assert_eq!(text(&active), "-@a|@b");
}

#[test]
fn the_sigil_stands_before_every_name() {
    let active = of(&[("a", And), ("b.c", Or)]);
    assert_eq!(text_of(Kind::Project, &active), "+a|+b.c");
}

#[test]
fn the_marks_follow_the_connectives() {
    let active = of(&[("a", And), ("b", Or), ("c", And), ("d", Not)]);
    let marks: Vec<_> = "abcdz".bytes().map(|n| mark(&active, &[n])).collect();
    assert_eq!(marks, [Some("="), Some("|"), Some("&"), Some("-"), None]);
    let lone = of(&[("a", Not)]);
    assert_eq!(mark(&lone, b"a"), Some("-"));
}

/// A name stepped off from the end of its cycle: the active names
/// before and after, written as `a -b|c`, and the mark of the first.
#[test]
fn a_name_off_hands_its_connective_to_the_alternative_after_it() {
    let table = [
        (of(&[("a", Not), ("b", Or)]), "a", "-@b", "-"),
        (of(&[("a", Not), ("b", Or), ("c", Or)]), "a", "-@b|@c", "-"),
        (of(&[("a", And), ("b", Or), ("c", Or)]), "b", "@a -@c", "="),
        (of(&[("a", Not), ("b", And)]), "a", "@b", "="),
        (of(&[("a", And), ("b", Not)]), "a", "-@b", "-"),
        (
            of(&[("a", And), ("b", Or), ("c", And), ("d", Not)]),
            "b",
            "@a @c -@d",
            "=",
        ),
    ];
    for (before, gone, shown, first) in table {
        let mut active = before;
        // The name is a `-` entry when it goes, as the cycle ends there.
        while active.iter().any(|t| t.name == gone.as_bytes()) {
            step(&mut active, gone.as_bytes());
        }
        assert_eq!(text(&active), shown, "{shown}");
        let head = active[0].name.clone();
        assert_eq!(mark(&active, &head), Some(first), "{shown}");
    }
}

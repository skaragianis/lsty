//! Hints that cut a loop, on lists where the links that lead back are many.

use super::{
    Counted, DoOpts, Env, Outcome, Result, chain, counted, finish, folder,
    target,
};

/// `L`, on a loop with `M`, that waits for the archived `W` too and for `n`
/// more, each at the end of a chain of `n`: `run` is refused, and says which
/// links of `L` lead back.
pub(super) fn beside_a_fan(
    n: usize,
    run: impl Fn(&Env<'_>) -> Result<Outcome>,
) -> Counted {
    let deps: Vec<_> = (0..n).map(|i| format!("dep:f{i}")).collect();
    let deps = deps.join(" ");
    let fan = (0..n).map(|i| format!("F{i} id:f{i} dep:c{}\n", n - 1));
    let fan = fan.collect::<String>();
    let todo = format!("L id:l dep:w dep:m {deps}\nM id:m dep:l\n{fan}");
    let dir = folder(todo + &chain(n), Some("x 2026-09-01 W id:w dep:l\n"));
    counted(|| {
        let err = run(&dir.env()).expect_err("a loop");
        let step = err.hint_said().expect("a step").cli();
        assert!(step.starts_with(b"use lsty undep 1 on 2 "));
    })
}

/// `n` archived tasks passed over, each to be cut from an open task on a loop
/// of its own, which waits for the end of one chain of `n` too.
pub(super) fn beside_a_chain(n: usize) -> Counted {
    let each = |i| {
        let last = n - 1;
        format!(
            "L id:l{i} dep:w{i} dep:m{i} dep:c{last}\nM id:m{i} dep:l{i}\n"
        )
    };
    let loops: String = (0..n).map(each).collect();
    let done = (0..n).map(|i| format!("x 2026-09-01 W id:w{i} dep:l{i}\n"));
    let done = done.collect::<String>();
    passed_over(n, &format!("A\n{loops}{}", chain(n)), &done, "undep ")
}

/// `n` archived tasks of two ids passed over, each with its half in the todo
/// file: the links lead to `a`, which waits for none, and `b` waits. No half
/// is looked for.
pub(super) fn of_halves(n: usize) -> Counted {
    let half = |i| match i % 2 {
        0 => format!("x 20{i:02}-09-01 A id:a\n"),
        _ => format!("x 20{i:02}-09-01 B id:b dep:a\n"),
    };
    let halves: String = (0..n).map(half).collect();
    let todo = format!("K\nQ dep:a\n{halves}");
    let counted = passed_over(n, &todo, &halves, "reopen ");
    let looked = counted.looked;
    assert!(looked < 16 * n, "{n} lines, no half looked for: {looked}");
    counted
}

/// The first line of `todo` given up with the `n` lines of `done`, each of
/// which is said to need `step` first.
fn passed_over(n: usize, todo: &str, done: &str, step: &str) -> Counted {
    let dir = folder(todo, Some(done));
    let all = (1..=n).map(|i| format!("done:{i}")).collect::<Vec<_>>();
    let all = target(&format!("1,{}", all.join(",")));
    let opts = DoOpts {
        wontdo: true,
        ..DoOpts::default()
    };
    counted(|| {
        let passed = finish(&dir.env(), &all, opts).expect("wontdo");
        let said = passed.messages().concat();
        let steps = String::from_utf8_lossy(&said).matches(step).count();
        assert_eq!(steps, n);
    })
}

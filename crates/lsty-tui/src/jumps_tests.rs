use std::{fmt::Write as _, fs, path::Path};

use crate::{
    messages,
    model::Model,
    test_util::{alone, deps, keys, reload, started, workdir},
};

fn model_of(dir: &Path) -> Model {
    started(deps(dir, alone()))
}

const LIST: &str = "A\nB\nC\nD\nE\n";
const TAGGED: &str = "A +keep\nB\nC +keep\nD +keep\nE +keep\n";

/// A row's expectation once its keys are done: the cursor's row, with
/// `<C-o>` not having refused; or that it refused, dim with its
/// reason.
enum Want {
    Row(usize),
    Refused,
}

struct Row {
    case: &'static str,
    fixture: String,
    keys: String,
    want: Want,
}

fn rows() -> Vec<Row> {
    let row = |case, fixture: &str, keys: &str, want| Row {
        case,
        fixture: fixture.to_owned(),
        keys: keys.to_owned(),
        want,
    };
    // 102 distinct rows, so a count with `G` pushes distinct places,
    // not one repeated one; the cap is 100.
    let cap_fixture = (1..=102).fold(String::new(), |mut s, n| {
        writeln!(s, "T{n}").unwrap_or_else(|e| panic!("{e}"));
        s
    });
    let fill = |n| {
        (2..=n).fold(String::new(), |mut s, n| {
            write!(s, "{n}G").unwrap_or_else(|e| panic!("{e}"));
            s
        })
    };
    let cap100 = fill(101);
    let cap101 = fill(102);
    let cap100_back = "<C-o>".repeat(100);
    let cap101_back = "<C-o>".repeat(101);
    // Passes the hidden B (does not drop it), lands on A; unhiding
    // lets a later jump reach B after all.
    let hide_reach = "GggjL/keep<CR><C-o><Esc><C-o>";
    vec![
        row("G", LIST, "jG<C-o>", Want::Row(1)),
        row("gg", LIST, "jgg<C-o>", Want::Row(1)),
        row("3G", LIST, "j3G<C-o>", Want::Row(1)),
        row("H", LIST, "jH<C-o>", Want::Row(1)),
        row("M", LIST, "jM<C-o>", Want::Row(1)),
        row("L", LIST, "jL<C-o>", Want::Row(1)),
        row(":3<CR>", LIST, "j:3<CR><C-o>", Want::Row(1)),
        row("gg at cursor", LIST, "gg<C-o>", Want::Refused),
        row("no forward", LIST, "GG<C-o><C-o>", Want::Refused),
        row("count 2", LIST, "jGgg3G2<C-o>", Want::Row(4)),
        row("count 2+1", LIST, "jGgg3G2<C-o><C-o>", Want::Row(1)),
        row("count gone", LIST, "jGgg3G2<C-o><C-o><C-o>", Want::Refused),
        row("count no forward", LIST, "GggG3G2<C-o><C-o>", Want::Refused),
        row("count past end", LIST, "G3<C-o>", Want::Row(0)),
        row("no repeat", LIST, "ggggG<C-o>", Want::Row(0)),
        row("no repeat gone", LIST, "ggggG<C-o><C-o>", Want::Refused),
        row("hide pass", TAGGED, "GggjL/keep<CR><C-o>", Want::Row(0)),
        row("hide reach", TAGGED, hide_reach, Want::Row(1)),
        row(
            "hide reach gone",
            TAGGED,
            &format!("{hide_reach}<C-o>"),
            Want::Refused,
        ),
        row(
            "cap 100",
            &cap_fixture,
            &format!("{cap100}{cap100_back}"),
            Want::Row(0),
        ),
        row(
            "cap 101",
            &cap_fixture,
            &format!("{cap101}{cap101_back}"),
            Want::Refused,
        ),
    ]
}

#[test]
fn c_o_goes_back_to_the_place_before_a_jump() {
    for row in rows() {
        let dir = workdir(row.fixture);
        let mut model = model_of(dir.path());
        keys(&mut model, &row.keys);
        let refused = model.message.text() == Some(messages::NO_JUMP_BACK);
        match row.want {
            Want::Row(want) => {
                assert_eq!(model.cursor, want, "{}", row.case);
                assert!(!refused, "{}", row.case);
            }
            Want::Refused => assert!(refused, "{}", row.case),
        }
    }
}

#[test]
fn c_o_follows_the_task_across_a_reload_not_the_row() {
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "G"); // pushes A (row 0); cursor to E (row 4).
    fs::write(dir.path().join("todo.txt"), "Z\nA\nB\nC\nD\nE\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    keys(&mut model, "<C-o>");
    // A moved to row 1, not row 0: the place was followed, not the row.
    assert_eq!(model.cursor, 1);

    // The task changed in place by another writer is still the task.
    let dir = workdir(LIST);
    let mut model = model_of(dir.path());
    keys(&mut model, "G");
    fs::write(dir.path().join("todo.txt"), "A +k\nB\nC\nD\nE\n")
        .unwrap_or_else(|e| panic!("{e}"));
    reload(&mut model);
    keys(&mut model, "<C-o>");
    assert_eq!(model.cursor, 0);
}

//! The keys on the tasks of a dependency loop made outside lsty.

use lsty_core::keys::{Action, Mode};

use super::{watched, write};
use crate::{
    hints::{self, dim},
    press::{Answer, Command},
    test_util::{Board, files, keys, reload, todo_of},
};

/// The keys of `watched`: a field's cancel, and `stop`, which has none.
pub(super) const BOUND: &str = "[insert]\ncancel = [\"<C-x>\"]\n\
    [normal]\nstop = [\"<F9>\"]\n[visual]\nstop = [\"<F9>\"]\n";

/// A key goes dim on a task of a loop only where the press is refused: not
/// on a task of no loop, nor over a selection whose write leaves the tasks of
/// the loop as they are.
#[test]
fn a_key_is_dim_on_a_loop_only_where_the_press_is_refused() {
    use Action::{
        CyclePriority as Up, CyclePriorityBack as Down, Delete, DueToday,
        Repeat, Stop, ToggleStart as Toggle, Wontdo,
    };
    const LOOP: &str = "Free\nA id:a dep:b\nB id:b dep:a\n";
    const DUE: &str = "Free\nA due:2026-09-29 id:a dep:b\nB id:b dep:a\n";
    const DOING: &str = "B id:b dep:a\nFree started:2026-09-29T0900Z\n\
        A started:2026-09-29T0900Z id:a dep:b\n";
    const ON_A: &str =
        "2 → 3 → 2 is a dependency cycle — use :undep 2 on 3 first";
    const ON_A_V: &str = "2 → 3 → 2 is a dependency cycle — use <Esc>, then :undep 2 on 3 first";
    const ON_DOING: &str =
        "3 → 1 → 3 is a dependency cycle — use :undep 3 on 1 first";
    const ON_DOING_V: &str = "3 → 1 → 3 is a dependency cycle — use <Esc>, then :undep 3 on 1 first";
    const UP: Command = Command::Step { forward: true };
    let back = Command::Step { forward: false };
    let dim_by = Answer::CoreRefuses;
    let lit = Answer::Resolved;
    let undep = "task 2 is blocked by 3 (B) (dependency cycle) — use :undep 2 on 3 first";
    let start = dim_by(Command::Start);
    let rows = [
        (LOOP, "j", Toggle, "t", start, undep),
        (LOOP, "j", Up, "<C-a>", dim_by(UP), ON_A),
        (LOOP, "j", Down, "<C-x>", dim_by(back), ON_A),
        (LOOP, "j", DueToday, "gD", dim_by(Command::Due), ON_A),
        (LOOP, "Vj", Up, "<C-a>", dim_by(UP), ON_A_V),
        (LOOP, "Vj", DueToday, "gD", dim_by(Command::Due), ON_A_V),
        (LOOP, "<C-a>j", Repeat, ".", dim_by(UP), ON_A),
        (LOOP, "", Up, "<C-a>", lit(UP), ""),
        (LOOP, "", DueToday, "gD", lit(Command::Due), ""),
        // the task of the loop is due today already
        (DUE, "Vj", DueToday, "gD", lit(Command::Due), ""),
        (LOOP, "Vj", Wontdo, "T", lit(Command::Wontdo), ""),
        (LOOP, "Vj", Delete, "d", lit(Command::Delete), ""),
        (DOING, "jj", Toggle, "t", dim_by(Command::Stop), ON_DOING),
        (DOING, "jVj", Toggle, "t", dim_by(Command::Stop), ON_DOING_V),
        (DOING, "jj", Stop, "<F9>", dim_by(Command::Stop), ON_DOING),
        (DOING, "j", Toggle, "t", lit(Command::Stop), ""),
        // the task of the loop is not underway
        (DOING, "Vj", Stop, "<F9>", lit(Command::Stop), ""),
    ];
    for (todo, first, action, key, want, said) in rows {
        let name = format!("{action:?} on {todo:?} after {first}");
        let (dir, mut model, _) = watched((todo, ""), &Board::default());
        keys(&mut model, first);
        let answer = model.answers()(action);
        // `.` is lit as what it repeats, without the command
        let want = match (action, want) {
            (Repeat, Answer::Resolved(_)) => Answer::Applies,
            (_, want) => want,
        };
        assert_eq!(answer, want, "{name}");
        if action == Toggle && want != Answer::CoreRefuses(Command::Start) {
            let word = hints::label(Mode::Normal, action, "", answer);
            assert_eq!(word, Some("stop"), "{name}");
        }
        let before = files(dir.path());
        keys(&mut model, key);
        assert_eq!(files(dir.path()) == before, dim(answer), "{name}");
        if dim(answer) {
            assert_eq!(model.message.text(), Some(said), "{name}");
        }
    }
}

/// A loop made outside, over the task `t` just stopped: the next `t` says so
/// and puts no claim back.
#[test]
fn t_after_a_stop_says_the_loop_made_since() {
    const DOING: &str = "A started:2026-09-29T0900Z id:a\nB id:b\n";
    let (dir, mut model, _) = watched((DOING, ""), &Board::default());
    keys(&mut model, "t");
    let looped = "A started:2026-09-29T0900Z id:a dep:b\nB id:b dep:a\n";
    write(&dir, "todo.txt", looped);
    reload(&mut model);
    keys(&mut model, "t");
    let said = "1 → 2 → 1 is a dependency cycle — use :undep 1 on 2 first";
    assert_eq!(model.message.text(), Some(said));
    assert_eq!(todo_of(dir.path()), looped);
}

//! The cost gate: what a write over every selected task costs, per task.
//! Each scenario runs at 25 and 100 tasks; the slope of allocation calls
//! and of the live-byte peak between them, per task, may not pass its pin.
//! Slopes are in hundredths per task.
//!
//! The table holds the pin and the value on main (commit 0cf60ffa0) for
//! each scenario. A pin above main's value is an allowance, of peak bytes:
//! plain `VGx` over twins.

use lsty_scripttest::workspace_root;
use lsty_tui::tuitest::script;

const SMALL: u64 = 25;
const LARGE: u64 = 100;

const CLAIM: &str = " started:2026-12-01T1000Z owner:agent2";

/// What a scenario may cost per task: the pin and main's value, for calls
/// then for peak bytes.
type Pin = ((u64, u64), (u64, u64));

/// A scenario: its steps and its pins for a plain list, the same with an
/// undo, a claimed list, and the same with an undo.
struct Case {
    name: &'static str,
    steps: &'static str,
    /// Whether each id is on two lines.
    twins: bool,
    pins: [Pin; 4],
}

fn run(case: &Case, claimed: bool, undo: bool, rows: u64) -> (u64, u64) {
    let steps = case.steps;
    let claim = if claimed { CLAIM } else { "" };
    let todo: String = (1..=rows)
        .flat_map(|i| {
            let id = format!(" id:w{}", i.div_ceil(2));
            let id = if case.twins { &id } else { "" };
            ["Task ", &i.to_string(), id, claim, "\n"].map(str::to_owned)
        })
        .collect();
    let undo = if undo { "keys u\n" } else { "" };
    let comment = format!("size 120 40\nstart\n{steps}{undo}status .*\n");
    let files = vec![("todo.txt".to_owned(), todo.into_bytes())];
    let root = workspace_root();
    let mut out = None;
    let stats = allocation_counter::measure(|| {
        out = Some(script(&root, "cost", &comment, files, false));
    });
    assert_eq!(out.map(|(done, _)| done), Some(Ok(())), "{steps}");
    (stats.count_total, stats.bytes_max)
}

/// The growth per task, in hundredths, between the two sizes.
fn slope(case: &Case, claimed: bool, undo: bool) -> (u64, u64) {
    let (c0, p0) = run(case, claimed, undo, SMALL);
    let (c1, p1) = run(case, claimed, undo, LARGE);
    let per = |a: u64, b: u64| b.saturating_sub(a) * 100 / (LARGE - SMALL);
    (per(c0, c1), per(p0, p1))
}

#[test]
fn a_write_costs_no_more_per_task_than_its_pin() {
    // The first run of the binary pays for one-time setup: take it here, so
    // that no case's slope depends on its place in the table.
    if let Some(first) = CASES.first() {
        run(first, false, false, SMALL);
    }
    let mut over = Vec::new();
    for case in CASES {
        for (i, pin) in case.pins.iter().enumerate() {
            let (claimed, undo) = (i >= 2, i % 2 == 1);
            let (calls, peak) = slope(case, claimed, undo);
            let name = format!(
                "{} {}{}",
                if claimed { "claimed" } else { "plain" },
                case.name,
                if undo { " u" } else { "" }
            );
            let ((c, cm), (p, pm)) = *pin;
            if calls > c || peak > p {
                over.push(format!(
                    "{name}: calls {calls} (pin {c}, main {cm}), \
                     peak {peak} (pin {p}, main {pm})"
                ));
            }
        }
    }
    assert!(over.is_empty(), "over the pin:\n{}", over.join("\n"));
}

const CASES: &[Case] = &[
    Case {
        name: "VGt",
        steps: "keys V G t\n",
        twins: false,
        pins: [
            ((2812, 4220), (79_808, 89_809)),
            ((3784, 5398), (77_406, 84_909)),
            ((4906, 7212), (116_570, 162_544)),
            ((6110, 8622), (111_597, 160_576)),
        ],
    },
    Case {
        name: "VGx",
        steps: "keys V G x\n",
        twins: false,
        pins: [
            ((2500, 4308), (75_397, 84_198)),
            ((3488, 5502), (75_396, 82_898)),
            ((5824, 8729), (132_046, 218_469)),
            ((7012, 10_124), (124_097, 219_526)),
        ],
    },
    Case {
        name: "VGd",
        steps: "keys V G d\n",
        twins: false,
        pins: [
            ((1489, 2397), (31_125, 34_245)),
            ((2962, 4069), (75_700, 85_346)),
            ((3597, 5402), (89_374, 169_540)),
            ((5286, 7290), (102_700, 150_060)),
        ],
    },
    Case {
        name: "VG:do",
        steps: "keys V G :\ntype do\nkeys <CR>\n",
        twins: false,
        pins: [
            ((3300, 4709), (75_397, 84_198)),
            ((4288, 5904), (75_396, 82_898)),
            ((7424, 9630), (132_046, 218_764)),
            ((8612, 11_025), (124_097, 219_821)),
        ],
    },
    Case {
        name: "VG:start",
        steps: "keys V G :\ntype start\nkeys <CR>\n",
        twins: false,
        pins: [
            ((3424, 4632), (79_808, 89_809)),
            ((4385, 5800), (77_406, 84_909)),
            ((6432, 8237), (122_857, 133_970)),
            ((7609, 9621), (116_508, 133_661)),
        ],
    },
    Case {
        name: "VG:append x",
        steps: "keys V G :\ntype append␣x\nkeys <CR>\n",
        twins: false,
        pins: [
            ((4148, 5756), (75_097, 82_798)),
            ((4984, 6798), (73_496, 80_998)),
            ((5364, 10_277), (93_897, 208_281)),
            ((6401, 11_521), (92_296, 209_138)),
        ],
    },
    Case {
        name: "VGx, twins",
        steps: "keys V G x\n",
        twins: true,
        pins: [
            ((3390, 7793), (99_582, 97_796)),
            ((4948, 9506), (99_988, 94_773)),
            ((5702, 14_937), (154_012, 320_161)),
            ((7558, 16_850), (148_074, 321_750)),
        ],
    },
];

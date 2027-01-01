//! The checks of the `hints` property: which list each name of a message is
//! of.

use lsty_core::{
    ops::{Change, ChangeKind, FileRecord, UndoRecord},
    todotxt::Eol,
};

use super::*;
use crate::{
    fuzzing::{named_lines, named_places, pressed},
    history::{History, Step},
};

/// Each line is where the record of the step says its file's write put it,
/// which no diff finds of a twin moved in todo.txt or of a copy written over
/// while done.txt grows; only of the write it recorded, as are the lines
/// the step moved between the files.
pub(super) fn lines_follow_the_step_that_wrote_them() {
    let nr = Nr::new;
    let file =
        |source, [pre, post]: [&[u8]; 2], kind, [from, to]: [u32; 2]| {
            let change = Change {
                kind,
                before: Vec::new(),
                after: Vec::new(),
                nr_before: nr(from),
                nr_after: nr(to),
                own: true,
                over: kind == ChangeKind::Changed,
                from: nr(from).filter(|_| kind == ChangeKind::Changed),
                eol: Eol::Lf,
            };
            let [pre, post] = [pre, post]
                .map(|f| lines(f).into_iter().map(Into::into).collect());
            FileRecord::new(source, pre, post, vec![change])
        };
    let [read, wrote] = [
        [b"A\nA\nB".to_vec(), b"x A\nx B".to_vec()],
        [b"A\nB\nA".to_vec(), b"x Z\nx B\nx C".to_vec()],
    ];
    let sides = |f: usize| [&*read[f], &*wrote[f]];
    let rec = UndoRecord {
        action: "test".to_owned(),
        files: vec![
            file(Source::Todo, sides(0), ChangeKind::Moved, [1, 3]),
            file(Source::Done, sides(1), ChangeKind::Changed, [1, 1]),
        ],
        unwritten: None,
    };
    let pairs = [Pair::of("A", "x Z")];
    let mut hist = History::default();
    let id = hist.new_step();
    hist.undo.push(Step::new(id, rec, Vec::new()));
    let other = [b"A\nC\nA".to_vec(), b"x Z\nx C\nx C".to_vec()];
    let (by_rec, kept) = ([Some(2), Some(0), Some(1)], [0, 1, 2].map(Some));
    for (top, files, want, paired) in [
        (Some(0), (&read, &wrote), (by_rec, Some(0)), true),
        (None, (&read, &wrote), (kept, None), false),
        (Some(1), (&read, &wrote), (kept, None), false),
        // a write of another before it or after it
        (Some(0), (&other, &wrote), (kept, Some(0)), false),
        (Some(0), (&read, &other), (kept, None), false),
    ] {
        let (shift, moved, onto) = pressed::moved(&hist, top, files);
        let got = (&shift[0][..], shift[1][0]);
        assert_eq!(got, (&want.0[..], want.1), "{top:?} {files:?}");
        let pairs = if paired { &pairs[..] } else { &[] };
        assert_eq!(moved, pairs, "{top:?} {files:?}");
        let over = if paired { &[(1, 0)][..] } else { &[] };
        assert_eq!(onto, over, "{top:?} {files:?}");
    }
}

/// A clause names its own row, and says whether it changed it, found it
/// already so, or left it (`changed since`), besides the rows it moves to.
pub(super) fn places_say_what_their_clause_does() {
    let rows = [
        (
            of(1, O::Pass(Pass::AlreadyDone, None)),
            [(1, Said::Already, At::After)].to_vec(),
        ),
        (since("b", &[2]), [(2, Said::Left, At::After)].to_vec()),
        (
            of(2, O::HasNo(b"owner:agent2".to_vec())),
            [(2, Said::Already, At::After)].to_vec(),
        ),
        (of(2, O::NotDates(vec![b"due:soon".to_vec()])), Vec::new()),
        (of(2, O::NotValid(vec![b"rec:x".to_vec()])), Vec::new()),
        (
            fixed(2, Fixed::IsArchived),
            [(2, Said::Already, At::After)].to_vec(),
        ),
        (
            of(2, O::Line(b"A already B".to_vec())),
            [(2, Said::Changed, At::After)].to_vec(),
        ),
        (
            C::Moved {
                first: row(3),
                second: Some(row(1)),
                back: false,
            },
            [
                (1, Said::Changed, At::Placed),
                (3, Said::Changed, At::Before),
            ]
            .to_vec(),
        ),
    ];
    for (said, want) in rows {
        let body = read([said]);
        let places = named_places(&body, false).into_iter();
        let places = places.map(|(n, c, at)| (n, c.kind.said(), at));
        assert!(places.eq(want), "{body:?}");
    }
    places_hold_of_their_rows();
}

/// Each name of a clause that is a line of a file (`line N`, `done:N`) is read
/// on the list its clause names it by: the left name of a move on the list
/// before the key, in an undo too; a hint's twins and the task it renews, on
/// the list after; a clause checked alone, as any other.
pub(super) fn lines_are_named_on_the_list_their_clause_reads() {
    let (todo, done) = (|n| line(n, false), |n| line(n, true));
    let moved = |first, second, back| C::Moved {
        first,
        second,
        back,
    };
    let rows = [
        (
            vec![C::Of(todo(1), O::Line(b"a".to_vec()))],
            false,
            vec![((0, 0), At::After)],
        ),
        (
            vec![C::Of(done(2), O::Line(b"a".to_vec()))],
            false,
            vec![((1, 1), At::After)],
        ),
        (vec![of(1, O::Line(b"a".to_vec()))], false, Vec::new()),
        (
            vec![moved(todo(3), Some(row(4)), false)],
            false,
            vec![((0, 2), At::Before)],
        ),
        (
            vec![moved(row(2), Some(todo(3)), true)],
            true,
            vec![((0, 2), At::Before)],
        ),
        (
            vec![C::Twins("b".into(), 2, vec![todo(2)])],
            false,
            vec![((0, 1), At::After)],
        ),
        (
            vec![C::Screen(Screen::RenewId(
                Shown::Line(Nr::new(4).unwrap()),
                Before::default(),
            ))],
            false,
            vec![((0, 3), At::After)],
        ),
        (
            vec![claim(todo(1), Phrase::Was, false)],
            false,
            vec![((0, 0), At::After)],
        ),
    ];
    for (said, undo, want) in rows {
        let body = read(said);
        let named = body.clauses.iter().flat_map(|c| named_lines(c, undo));
        assert!(named.eq(want), "{body:?}");
    }
}

/// A name stands for one line on its own side of the key: before it a row
/// is of the list the key read, and an id or a line of the files on disk,
/// whatever row showed that line; after it each is of the list and the files
/// the key left, where a line a row shows is named by the row alone.
pub(super) fn names_are_read_on_their_own_side(after: &Files) {
    let id = |id: &str| Name::Id(id.into());
    let before = [b"C id:c\nA id:a\nB dep:a".to_vec(), Vec::new()];
    let listed = [b"A id:a".to_vec(), Vec::new()];
    let was = HashMap::from([(1, (0, 0)), (2, (0, 1))]);
    let now = HashMap::from([(1, (0, 3)), (3, (0, 0))]);
    let mut press = press(&was, &[]);
    (press.files, press.listed) = ([&before, after], &listed);
    let [was, now_is] = [(At::Before, &before), (At::After, after)];
    for (name, (side, files), want) in [
        (Name::Row(1), (At::Before, &listed), Some((0, 0))),
        (Name::Row(3), was, None),
        (Name::Line(2), was, Some((0, 1))),
        (id("a"), was, Some((0, 1))),
        (id("c"), was, Some((0, 0))),
        (id("e"), was, None),
        (Name::Row(1), now_is, Some((0, 3))),
        (Name::Row(1), (At::Placed, after), Some((0, 3))),
        (Name::Row(2), now_is, None),
        (Name::Line(2), now_is, Some((0, 1))),
        (Name::Line(1), now_is, None),
        (Name::Done(2), now_is, Some((1, 1))),
        (id("a"), now_is, None),
        (id("c"), now_is, Some((0, 2))),
        (id("e"), now_is, Some((1, 1))),
        (id("f"), now_is, None),
        (id("h"), now_is, None),
        (Name::Words("A".into()), now_is, None),
    ] {
        let at = || press.spot(&name, side, &now);
        let at = catch_unwind(AssertUnwindSafe(at)).ok();
        assert_eq!(at, want.map(|at| (files, at)), "{name:?} {side:?}");
    }
    press.moved = [&[None, Some(2)], &[]];
    assert_eq!(
        [press.left((0, 0)), press.left((0, 1))],
        [&b""[..], b"C id:c"]
    );
    // a key that wrote nothing took no line away, whatever the list holds
    press.files = [&listed; 2];
    press.moved = [&[]; 2];
    assert_eq!(press.back((0, 0)), Some((0, 0)));
    assert_eq!(press.left((0, 0)), b"A id:a");
}

/// A clause says what its key did to the line it names: an undo of an add,
/// the task it took out, a line of the files before it; a key, the task it
/// did, not one done before it that only moved down, and the next task it
/// added, not the done line of the one it archived.
pub(super) fn a_clause_says_what_its_key_did() {
    let texts = |[todo, done]: [&str; 2]| [todo, done].map(Vec::from);
    let added = |n| {
        let name = line(n, false);
        let added = O::Added(Added::Added, None, task_words("N"));
        vec![C::Of(name, added)]
    };
    let next = |n, due| {
        of(n, O::NextAdded(task_words("R"), format!("due 2026-{due}")))
    };
    let did = |n| vec![done(n, "R"), next(2, "10-01")];
    let sent = |n, due| vec![done(1, "R"), archived_to(Some(4)), next(n, due)];
    let undo = Some(Action::Undo);
    let took = (undo, [["N\nM", ""], ["M\nN", ""]], SAME.as_slice());
    let r = "R due:2026-09-30 rec:1d";
    let two = format!("{r}\nx 2026-09-29 R due:2026-09-29");
    let three = "x 2026-09-30 R due:2026-09-30\nR due:2026-10-01 rec:1d\n\
                 x 2026-09-29 R due:2026-09-29";
    let doing = (None, [[&*two, ""], [three, ""]], &[Some(0), Some(2)][..]);
    let one = ["R due:2026-10-01 rec:1d", "x 2026-09-30 R due:2026-09-30"];
    let sending = (None, [[r, ""], one], &[None][..]);
    let rows = HashMap::from([(1, (0, 0)), (2, (0, 1)), (3, (0, 2))]);
    let after = HashMap::from([(1, (0, 0)), (4, (1, 0))]);
    let none = Rows::new();
    for (said, (aim, files, moved), now, want) in [
        (read(again(Way::Undo, added(1))), took, &none, true),
        (read(again(Way::Undo, added(2))), took, &none, false),
        (read(did(1)), doing, &rows, true),
        (read(did(3)), doing, &rows, false),
        (read(sent(1, "10-01")), sending, &after, true),
        (read(sent(4, "09-30")), sending, &after, false),
    ] {
        let files = files.map(texts);
        let told = format!("{said:?}");
        let pairs = super::sent([&files[0], &files[1]]);
        let mut press = press(&rows, &[]);
        (press.said, press.aim) = (said, aim);
        press.files = [&files[0], &files[1]];
        press.listed = &files[0];
        press.pairs = &pairs;
        press.moved = [moved, &[]];
        let held = || echoes_held(&press, now, &Board::default());
        let held = catch_unwind(AssertUnwindSafe(held)).is_ok();
        assert_eq!(held, want, "{told}");
    }
}

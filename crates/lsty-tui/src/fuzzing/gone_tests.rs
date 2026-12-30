//! The checks of the `hints` property: what a paste says of a dependent a
//! write behind the list took out.

use Writer::{Key, Other, Undo};

use super::*;
use crate::fuzzing::clip::unowed;

/// Where a write from `from` to `to` puts each line of todo.txt, as its
/// record would: a line that changed in its `dep:` tags alone is paired.
pub(super) fn recorded(from: &Files, to: &Files) -> Vec<Option<usize>> {
    let [from, to] = [from, to].map(|f| {
        let words = lines(&f[0])
            .into_iter()
            .map(|l| crate::fuzzing::but_deps(l).join(&b' '));
        words.collect::<Vec<_>>()
    });
    lineid::remap(&from, &to)
}

/// `clip` after a key of the list whose write, from the first files to the
/// second, put their rows where `moved` has them and left the undo and redo
/// stacks `stacks`.
fn followed(
    mut clip: Clip,
    moved: &Moved,
    files: [&Files; 2],
    stacks: ([usize; 2], Option<crate::history::Way>),
) -> Clip {
    for links in &mut clip.links {
        links.follow(moved, files.into(), stacks);
    }
    clip
}

/// A line of the clipboard holds the dependents a write that took it out
/// unlinked, until the clipboard changes, a paste, or a write that puts it
/// back with its `dep:`.
pub(super) fn unlinks_are_read(files: &impl Fn(&[u8]) -> Files) {
    let [was, gone] = [files(b"B id:b\nH dep:b"), files(b"H")];
    // no write of a step unlinks: no row of it is read
    let step = |cut, pasted, from: &Files, to: &Files, board: &[u8]| {
        clip_after(cut, (pasted, ([1, 0], None), &[]), (from, to), (board, 0))
    };
    let held = |cut: &Clip| -> Vec<Vec<u8>> {
        let since = cut.usable().flat_map(|l| &l.since);
        since.map(|s| s.left.clone()).collect()
    };
    // The cut takes line 0 out: the dependent goes up a row.
    let (cut, none) =
        ((false, ([1, 0], None), &[None, Some(0)][..]), [b""; 0]);
    let cut = clip_after(Clip::default(), cut, (&was, &gone), (b"B id:b", 0));
    assert_eq!(held(&cut), [b"H"]);
    // An edit keeps it; a second unlink keeps the first; the undo of the
    // cut and a paste take it, a new clipboard ends it.
    let edited = files(b"H +r");
    let kept = step(cut.clone(), false, &gone, &edited, b"B id:b");
    let again = files(b"B id:b\nH +r dep:b");
    let again = step(kept.clone(), false, &again, &edited, b"B id:b");
    assert!(held(&kept) == [b"H"] && held(&again) == [b"H"]);
    let back = {
        let moved = rows_kept((&gone[0], &was[0]));
        let undo = Some(crate::history::Way::Undo);
        followed(cut.clone(), &moved, [&gone, &was], ([0, 1], undo))
    };
    let pasted = step(cut.clone(), true, &gone, &gone, b"B id:b");
    let same = (false, ([1, 0], None), &*rows_kept((&gone[0], &gone[0])));
    let yanked = clip_after(cut.clone(), same, (&gone, &gone), (b"H", 1));
    taken_by_step(&cut, &back, files);
    // so does an undo of the cut refused for a loop, not one that was not
    let undo = Some(crate::history::Way::Undo);
    let [mut looped, mut stands] = [cut.clone(), cut.clone()];
    looped.looped([0, 0], undo);
    stands.looped([1, 0], undo);
    assert_eq!(held(&stands), [b"H"]);
    for cut in [back, pasted, yanked, looped] {
        assert_eq!(held(&cut), none);
    }
    dependents_are_rows(files);
    unlinks_go(&cut, files);
    writes_take_lines_out();
    pastes_say_unrestored(&cut, files);
}

/// The dependents a cut of the lines of the clipboard unlinked: each line
/// on a row the record of the write pairs (`moved`, else [`recorded`])
/// that lost the `dep:` on the id of a line and nothing else; with none,
/// the clipboard holds no line.
fn dependents_are_rows(files: &impl Fn(&[u8]) -> Files) {
    // the todo file before and after, the clipboard, the record's rows,
    // the dependents held as left
    type Row<'a> = ([&'a [u8]; 3], Option<&'a Moved>, &'a [&'a [u8]]);
    let was = &b"B id:b\nH dep:b"[..];
    let rows: [Row<'_>; 10] = [
        // each line holds its own
        (
            [
                b"A id:a\nB id:b\nK dep:a\nH dep:b",
                b"K\nH",
                b"A id:a\nB id:b",
            ],
            None,
            &[b"K", b"H"],
        ),
        // one that keeps the `dep:` on the id is none of its own
        (
            [
                b"B id:b\nC id:c\nH dep:b\nK dep:b dep:c",
                b"H\nK dep:b",
                b"B id:b\nC id:c",
            ],
            None,
            &[b"H", b"K dep:b"],
        ),
        // one left a twin of a line the cut took out is its row's
        (
            [b"B id:b\nH\nH dep:b", b"H", b"B id:b\nH"],
            Some(&[None, None, Some(0)]),
            &[b"H"],
        ),
        // a line with other words than were yanked is still its task's
        ([was, b"H", b"C id:b"], None, &[b"H"]),
        // not an edit, a line the clipboard lacks, one that stays, or one
        // the write changed in more than its `dep:` tags
        ([was, b"H", b"C id:c"], None, &[]),
        ([was, b"B id:b\nH dep:b +r", b"B id:b"], None, &[]),
        ([was, b"B id:b\nH", b"B id:b"], None, &[]),
        ([was, b"H +r", b"B id:b"], Some(&[None, Some(0)]), &[]),
        // nor a line of tags alone that the cut took out with it, which
        // has the words of the blank row it left; one that stays is held
        (
            [b"B id:b\n dep:b", b"\n\n", b"B id:b\n dep:b"],
            Some(&[Some(0), Some(1)]),
            &[],
        ),
        (
            [b"B id:b\n dep:b\nH dep:b", b"\n\nH", b"B id:b\n dep:b"],
            Some(&[Some(0), Some(1), Some(2)]),
            &[b"H"],
        ),
    ];
    for ([before, after, board], moved, want) in rows {
        let [before, after] = [before, after].map(files);
        let moved =
            moved.map_or_else(|| recorded(&before, &after), <[_]>::to_vec);
        let cut = clip_after(
            Clip::default(),
            (false, ([1, 0], None), &moved),
            (&before, &after),
            (board, 0),
        );
        let since = cut.links.iter().flat_map(|l| &l.since);
        let held: Vec<_> = since.map(|s| &s.left[..]).collect();
        let to = String::from_utf8_lossy(&after[0]);
        assert_eq!(held, want, "{to}");
        assert_eq!(cut.links.is_empty(), want.is_empty(), "{to}");
    }
}

/// A dependent a cut unlinked is gone after the writes behind the list of a
/// row when it says so: no task line where the list followed it, none with
/// its line, and no write that added a task line, also when one moved the
/// dependent's line or changed the number of lines, or to done.txt; once
/// twinned (also when the cut was made) or moved, also past another task
/// as it went, never; blank lines that come or move do not count.
pub(super) fn unlinks_go(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    let rows: [(&[&str], bool); 13] = [
        (&[" "], true),
        (&["H"], false),
        (&[" \nH"], false),
        (&["\nH\nX"], false),
        (&["C\nH +x"], false),
        (&["\nZ"], false),
        (&["H\nH", " "], false),
        (&["\nH\nC", "\nC\nH", "\nH"], false),
        (&["\n\nH", "\n \n ", "\n \n \n "], true),
        (&[" ", "Z"], false),
        (&["H\nX\nY", "Y\nX"], false),
        (&["\n\nH\nC", "\nC"], true),
        (&["H\nC\n ", " \nC"], true),
    ];
    for (writes, want) in rows {
        let mut cut = cut.clone();
        for before in writes {
            cut.behind(&files(before.as_bytes()));
        }
        let last = files(writes[writes.len() - 1].as_bytes());
        assert_eq!(clip::gone(&cut, "b", &last) > 0, want, "{writes:?}");
    }
    // One of two twins that goes moved: never gone after.
    let twins = [files(b"B id:b\nH dep:b\nH"), files(b"H\nH")];
    let moved = recorded(&twins[0], &twins[1]);
    let after = (false, ([1, 0], None), &*moved);
    let mut twin = clip_after(
        Clip::default(),
        after,
        (&twins[0], &twins[1]),
        (b"B id:b", 0),
    );
    for write in ["H", " "] {
        twin.behind(&files(write.as_bytes()));
    }
    assert_eq!(clip::gone(&twin, "b", &files(b" ")), 0);
    let mut done = cut.clone();
    done.behind(&[b" ".to_vec(), b"X".to_vec()]);
    assert_eq!(clip::gone(&done, "b", &files(b" ")), 0);
}

/// An undo or a redo gives the dependent its line at that step; one the
/// list refused, which wrote nothing, drops the step it popped. An undo
/// below the cut moves and changes it as a key does.
pub(super) fn steps_are_kept(changed: &impl Fn(&[Write<'_>]) -> bool) {
    let [a, b]: [&[u8]; 2] = [b"\n(A) H\n", b"\n(B) H\n"];
    let raised = [(b'+', [&b"\nH\n"[..], a]), (b'+', [a, b])];
    assert!(changed(&[raised[0], raised[1], (b'u', [b, a])]));
    let h: &[u8] = b"\nH\n";
    let again = [(b'u', [b, a]), (b'u', [a, h]), (b'r', [h, a])];
    assert!(changed(&[&raised[..], &again].concat()));
    // A refused undo keeps the line the key raised; a refused redo drops
    // the step it popped, and the next redo takes the one under it.
    assert!(changed(&[raised[0], (b'U', [a, a])]));
    let other = (b'+', [a, a]);
    let [raise_b, back_b] = [(b'+', [a, b]), (b'u', [b, a])];
    let undone = [(b'u', [a, a]), (b'R', [a, a]), (b'r', [a, b])];
    assert!(changed(
        &[&[raised[0], other, raise_b, back_b][..], &undone].concat()
    ));
    // A write behind the list that types its words on the row of its line
    // out leaves it out: the undo gives it back on the line it wrote.
    let typed = [
        (b'+', [h, b"\n\n"]),
        (b'b', [h, h]),
        (b'u', [h, b"\nH\nH\n"]),
        (b'+', [b"\nH\nH\n", b"\nH +r\nH\n"]),
    ];
    assert!(!changed(&typed));
    // Once a write behind the list put its twin on its old row, the undo
    // follows it by the step, not to that row.
    let [mixed, both]: [&[u8]; 2] = [b"\nH\n(A) H\n", b"\nH\nH\n"];
    assert!(!changed(&[
        raised[0],
        (b'b', [a, mixed]),
        (b'u', [mixed, both]),
        (b'+', [both, b"\n(A) H\nH\n"]),
    ]));
    // Below the cut, and refused there: the redo takes the raise.
    assert!(changed(&[(b'u', [h, b"\nH +r\n"])]));
    assert!(changed(&[
        raised[0],
        (b'u', [a, h]),
        (b'U', [h, h]),
        (b'r', [h, a])
    ]));
}

/// A write only took lines out when it added no task line, moved none and
/// left no twin of one that went; blank lines come and go, but a task line
/// that passes one moved.
pub(super) fn writes_take_lines_out() {
    let rows = [
        ("\nB\nC", "\nC", true),
        ("\nB\nC", "C", true),
        ("\nB\nC", "\n\nC", true),
        ("\nB\nC", "\nC\n\n", true),
        ("  \nB\nC", "\nC", true),
        ("\n\nB\nC", "\nC", true),
        ("\nB\nC", "C\n\n", true),
        ("C\n\n\n", "\n\nC", true),
        ("\nB\nC", "\nC\nB", false),
        ("\nB\nC", "\nZ\nC", false),
        ("B\nB\nC", "B\nC", false),
        ("\nB\nC", "\n# x\nC", false),
    ];
    for (from, to, want) in rows {
        let took = clip::took_only(from.as_bytes(), to.as_bytes());
        assert_eq!(took, want, "{from:?} {to:?}");
    }
    // the product reads the same: every pair of files of up to 3 lines
    let mut files = vec![Vec::<&str>::new()];
    let mut from = 0;
    for _ in 0..3 {
        let to = files.len();
        for at in from..to {
            for l in ["", " ", "a", "b"] {
                files.push([&files[at][..], &[l]].concat());
            }
        }
        from = to;
    }
    let text =
        |f: &[&str]| f.iter().flat_map(|l| [*l, "\n"]).collect::<String>();
    for (from, to) in
        files.iter().flat_map(|f| files.iter().map(move |t| (f, t)))
    {
        let product = lineid::kept(from, to).took_only;
        let check =
            clip::took_only(text(from).as_bytes(), text(to).as_bytes());
        assert_eq!(check, product, "{from:?} {to:?}");
    }
}

/// The clipboard, the todo and done files a write behind the list left,
/// the todo file the paste read, what it says, and whether that holds.
type Gone<'a> = (&'a Clip, [&'a str; 2], &'a str, &'a [C], bool);

/// A paste says gone of a dependent a write behind the list surely took
/// out, unless the list's keys put a task on its row, and changed since
/// only after such a write, unless it surely kept the dependent where it
/// stands as the cut left it, or blank.
pub(super) fn pastes_say_gone(cut: &Clip, files: &impl Fn(&[u8]) -> Files) {
    let gone: &[C] = &[C::DependentGone("b".into(), 1)];
    let changed = &[
        C::DependentChanged("b".into(), 1),
        C::Unrestored("b".into()),
    ];
    let blanked = blanked(cut, files);
    // a write behind the list put two lines in done.txt
    let mut done_two = cut.clone();
    done_two.behind(&[b"H".to_vec(), b"A\nB".to_vec()]);
    // a write behind the list put a blank line and a task after it: a
    // blank line that moves is no reorder, but a row left blank makes it
    // unsure; one with two blank lines, a twin of which goes; one that put
    // a line after it, and one that twinned it
    let texts: [&[u8]; 4] = [b"H\n \nX", b"H\n \n ", b"H\nA", b"H\nH"];
    let [wide, blanks, twinned, twice] = texts.map(|text| {
        let mut clip = cut.clone();
        clip.behind(&files(text));
        clip
    });
    let back =
        given_back(&blanked, files, (b" \nZ", b"H\nZ"), &[Some(0), Some(1)]);
    let [reopened, undone, first, both] = reopened(&blanked, files);
    let rows: [Gone<'_>; 29] = [
        (cut, [" ", ""], " ", gone, true),
        (cut, [" ", ""], " ", changed, false),
        (cut, [" ", ""], "Z", &[], true),
        (cut, ["H", ""], "H", changed, false),
        (cut, ["H +r", ""], "H +r", changed, true),
        (cut, ["H\nZ", ""], "H\nZ", changed, false),
        (cut, ["H\nH", ""], "H\nH", changed, true),
        (&wide, ["H\nX\n ", ""], "H\nX\n ", changed, false),
        (&wide, [" \nH\n ", ""], " \nH\n ", changed, true),
        (&blanks, ["H\n ", ""], "H\n ", changed, false),
        (&twinned, [" \nH", ""], " \nH", changed, true),
        (&twice, ["H\nH\nZ", ""], "H\nH\nZ", changed, true),
        (&blanked, [" \n\n", ""], " \n\n", changed, false),
        (&blanked, [" \n\n", ""], " \n\n", gone, true),
        (&blanked, [" \n\n", ""], " \n\n", &changed[1..], false),
        (&blanked, [" \nZ", ""], " \nZ", changed, true),
        (&blanked, [" \nZ", ""], " \nZ", gone, false),
        (&blanked, [" \n\n", ""], " \n\n", &[], false),
        (&back, ["H\nZ", ""], "H\nZ", changed, false),
        (&back, ["H\nZ", ""], "H\nZ", &[], true),
        (&done_two, [" ", "B\nA"], " ", changed, true),
        (&reopened, [" \nH", ""], " \nH", changed, true),
        (&reopened, [" \nH", ""], " \nH", gone, false),
        (&undone, [" ", ""], " ", changed, false),
        (&undone, [" ", ""], " ", gone, true),
        (&first, [" \nH", ""], " \nH", changed, true),
        (&first, [" \nH", ""], " \nH", gone, false),
        (&both, [" ", ""], " ", changed, false),
        (&both, [" ", ""], " ", gone, true),
    ];
    let shown = HashMap::new();
    for (clip, [todo, done], before, said, holds) in rows {
        let mut clip = clip.clone();
        clip.behind(&[todo, done].map(|f| f.as_bytes().to_vec()));
        let mut press = press(&shown, &[]);
        press.said =
            read([&[C::Count(Count::Pasted(1, 1, 0))], said].concat());
        let before = [before, done].map(|f| f.as_bytes().to_vec());
        let check = || clip::changed_since(&clip, &press, (&before, true));
        let held = catch_unwind(AssertUnwindSafe(check)).is_ok();
        assert_eq!(held, holds, "{todo:?} {done:?} {said:?}");
    }
}

/// A paste says `changed since` of a dependent `J` moved and a priority
/// then changed, of one whose priority changed with its twins', which
/// leaves the same lines in another order, of two with one text, each given
/// a priority of its own, and of one below a line `O` added; and `is gone`
/// of one that was the last line, with no line break, which `d` may also
/// cut with the prerequisite. One it put back on a claimed dependent stops
/// it: both are said of the one line.
fn changes_are_said() {
    let five = "B id:b\nH dep:b\n(A) H\n(B) H\n(C) H\n(D) H\nX";
    let three = "B id:b\nH dep:b\nX";
    // the setup 16 archives done tasks
    for ((setup, todo), pressed, said) in [
        ((0, three), &["dd", "J", "+", "p"][..], "2 changed"),
        ((0, five), &["dd", "5+", "p"], "1 changed"),
        (
            (0, "B id:b\nH dep:b\nH dep:b\nX"),
            &["dd", "+", "j", "+", "+", "p"],
            "1, 2 changed since; dep:b not restored",
        ),
        (
            (0, three),
            &["dd", "O", "A", "<CR>", "j", "+", "p"],
            "2 changed since",
        ),
        (
            (16, "B id:b\nH dep:b\nH dep:b"),
            &["dd", "k", "G", "x", "u", "x", "p"],
            "relinked 1; a dependent of b is gone",
        ),
        (
            (0, "H dep:b\nB id:b\nC dep:b"),
            &["j", "V", "j", "d"],
            "2 tasks changed; unblocked 1",
        ),
        (
            (0, "A\nB id:b\nC dep:b started:2026-09-29T0700Z owner:a"),
            &["gg", "j", "dd", "p"],
            "relinked 2; 2 stopped: waits for 3 (was claimed by a)",
        ),
        (
            (
                0,
                "A\nB id:b\nstarted:2026-09-29T0700Z 2026-09-01 C dep:b \
                 owner:a",
            ),
            &["gg", "j", "dd", "p"],
            "relinked 2; 2 stopped: waits for 3 (was claimed by a)",
        ),
        (
            (0, "A\nB id:b\nstarted:2026-09-29T0700Z x C dep:b"),
            &["gg", "j", "dd", "p"],
            "relinked 2; 2 stopped: waits for 3",
        ),
        (
            (0, "A\nB id:b\ndep:b 2026-09-01 C"),
            &["gg", "j", "dd", "p"],
            "moved 1 task; relinked 2",
        ),
    ] {
        let mut side = Side::new(todo.as_bytes(), setup);
        for key in pressed {
            side.checked(key, &[]);
        }
        let text = side.model.message.text().unwrap_or_default();
        assert!(text.contains(said), "{pressed:?} said {text}");
    }
}

/// The clipboard cut, what the list's own key then left, then a write
/// behind it, and the paste; what it says, and the checks that refuse it.
type Counted = (&'static str, [&'static str; 3], Vec<C>, &'static str);

/// The pastes [`pastes_count`] judges.
fn counted() -> [Counted; 26] {
    let gone = |id: &str, n| vec![C::DependentGone(id.into(), n)];
    let not = |id: &str| C::Unrestored(id.into());
    let lost = |id: &str, n| vec![C::DependentChanged(id.into(), n), not(id)];
    let since =
        |n: usize| vec![C::ChangedSince((1..=n).map(row).collect()), not("b")];
    let (one, twins, two) = ("B id:b", "B id:b\nC id:b", "B id:b\nC id:c");
    let both = "H dep:b\nK dep:b\nB id:b";
    let (own, own_put) = ("H +r\nK", "H +r\nK dep:b\nB id:b");
    let (copy, copied) =
        ("H dep:b\nK\nB id:b", "H dep:b\nK dep:t1\nB id:b\nB id:t1");
    let (out, out_put) = ("K", "K dep:b\nB id:b");
    let (all, all_put) = ("H +r\nK +r", "H +r\nK +r\nB id:b");
    [
        (one, ["", "", both], vec![], ""),
        (one, ["", "", both], lost("b", 1), "changed over"),
        (one, ["", all, all_put], lost("b", 2), ""),
        (one, ["", all, all_put], lost("b", 1), "missing"),
        (one, ["", own, own_put], lost("b", 1), ""),
        (one, ["", own, own_put], lost("b", 2), "changed over"),
        // changed by the list's own key, said by row
        (one, [own, "", own_put], since(1), ""),
        (one, [own, "", own_put], since(2), "over"),
        (one, [all, "", all_put], since(2), ""),
        (one, [all, "", all_put], since(1), "missing"),
        // one that holds the link again is left unsaid, but for one a write
        // behind the list gave it
        (one, [copy, "", copied], vec![], ""),
        (one, [copy, "", copied], since(1), "over"),
        (one, ["", "H dep:b\nK", both], lost("b", 1), ""),
        // gone
        (one, ["", out, out_put], gone("b", 1), ""),
        (one, ["", out, out_put], gone("b", 2), "changed over"),
        (one, ["", " ", " \nB id:b"], gone("b", 2), ""),
        (one, ["", " ", " \nB id:b"], gone("b", 1), "changed missing"),
        // twins of one id hold the same dependents
        (twins, ["", all, all_put], lost("b", 2), ""),
        (twins, ["", all, all_put], lost("b", 3), "changed over"),
        (twins, ["", " ", " \nB id:b"], gone("b", 2), ""),
        (twins, ["", " ", " \nB id:b"], gone("b", 3), "changed over"),
        (twins, ["", own, own_put], lost("b", 1), ""),
        // each of two ids by its own
        (
            two,
            ["", all, all_put],
            [lost("b", 1), lost("c", 1)].concat(),
            "",
        ),
        (two, ["", all, all_put], lost("b", 1), "missing"),
        (
            two,
            ["", " ", " \nB id:b"],
            [gone("b", 1), gone("c", 1)].concat(),
            "",
        ),
        (two, ["", " ", " \nB id:b"], gone("b", 1), "changed missing"),
    ]
}

/// What a paste says of the dependents it did not put back is judged by
/// how many of each id: no fewer than are surely lost, no more than are or
/// than it left, and the dependents of twins once.
pub(super) fn pastes_count(files: &impl Fn(&[u8]) -> Files) {
    for (cut, writes, said, refused) in counted() {
        // the last of the dependents waits for the last line cut
        let last = &cut[cut.len() - 1..];
        let was = files(format!("{cut}\nH dep:b\nK dep:{last}").as_bytes());
        let mut now = files(b"H\nK");
        let moved = recorded(&was, &now);
        let step = (false, ([1, 0], None), &*moved);
        let board = (cut.as_bytes(), 0);
        let mut clip = clip_after(Clip::default(), step, (&was, &now), board);
        let [key, behind, wrote] = writes.map(|f| files(f.as_bytes()));
        if !writes[0].is_empty() {
            let moved = recorded(&now, &key);
            clip = followed(clip, &moved, [&now, &key], ([2, 0], None));
            now = key;
        }
        if !writes[1].is_empty() {
            clip.behind(&behind);
            now = behind;
        }
        let got = refusals(&clip, [&now, &wrote], &said);
        assert_eq!(got, refused, "{cut:?} {writes:?} {said:?}");
    }
    cuts_count(files);
    changes_are_said();
}

/// The checks that refuse what a paste of `clip`, from the first files to
/// the second, says (`said`) of the dependents it did not put back.
fn refusals(clip: &Clip, [now, wrote]: [&Files; 2], said: &[C]) -> String {
    let shown = HashMap::new();
    let moved = recorded(now, wrote);
    let mut press = press(&shown, &[]);
    press.said = read([&[C::Count(Count::Pasted(1, 1, 0))], said].concat());
    press.moved[0] = &moved;
    let holds =
        |check: &dyn Fn()| catch_unwind(AssertUnwindSafe(check)).is_ok();
    let checks = [
        (
            "changed",
            holds(&|| clip::changed_since(clip, &press, (now, true))),
        ),
        (
            "over",
            holds(&|| clip::not_over(clip, &press, [now, wrote])),
        ),
        ("missing", unrestored(clip, &press.said, now).is_empty()),
    ];
    let refused: Vec<_> =
        checks.iter().filter(|c| !c.1).map(|c| c.0).collect();
    refused.join(" ")
}

/// Who wrote the todo file, and what it then holds.
type Step<'a> = (Writer, &'a str);

#[derive(Clone, Copy, Debug)]
enum Writer {
    /// A key of the list.
    Key,
    /// The undo of the last key.
    Undo,
    /// Another program.
    Other,
}

/// `clip` after a key of the list, which wrote `to` over `now` and left the
/// undo and redo stacks `stacks`: it added or took out the last lines alone.
fn keyed(
    clip: Clip,
    [now, to]: [&Files; 2],
    stacks: ([usize; 2], Option<crate::history::Way>),
) -> Clip {
    let rows = lines(&to[0]).len();
    let moved: Vec<_> = (0..lines(&now[0]).len())
        .map(|row| Some(row).filter(|r| *r < rows))
        .collect();
    let clip = followed(clip, &moved, [now, to], stacks);
    let board = (&b"B id:b\nC id:b\nD id:d"[..], 0);
    clip_after(clip, (false, stacks, &moved), (now, to), board)
}

// what is written between the cut that left `H` and `K`, its `B id:b` gone
// with the `dep:b` of `H`, and the last write before the paste: the second
// cut takes out `C id:b` or `D id:d`
const OTHER: &[Step<'_>] = &[(Key, "H\nK dep:b\nC id:b"), (Key, "H\nK")];
const SAME: &[Step<'_>] = &[(Key, "H dep:b\nK\nC id:b"), (Key, "H\nK")];
const UNSURE: &[Step<'_>] = &[
    (Other, "H +r\nK"),
    (Key, "H +r dep:b\nK\nC id:b"),
    (Key, "H +r\nK"),
];
const AGAIN: &[Step<'_>] = &[
    (Other, "H +r\nK"),
    (Key, "H +r dep:b\nK\nC id:b"),
    (Key, "H +r\nK"),
    (Key, "H +r dep:b\nK\nC id:b"),
    (Key, "H +r\nK"),
];
const UNDONE: &[Step<'_>] = &[
    (Undo, "H dep:b\nK\nB id:b"),
    (Key, "H\nK dep:b\nC id:b"),
    (Key, "H\nK"),
];
const TWO: &[Step<'_>] = &[(Key, "H +r dep:d\nK\nD id:d"), (Key, "H +r\nK")];
const REWORDED: &[Step<'_>] = &[
    (Key, "H +r\nK"),
    (Key, "H +r dep:b\nK\nC id:b"),
    (Key, "H +r\nK"),
];

// `H` taken out, its twin then typed
const TYPED: &[Step<'_>] = &[(Other, "K")];
// a paste of `C id:b` undone, and then the first cut
const PASTED: &[Step<'_>] = &[
    (Key, "H\nK dep:b\nC id:b"),
    (Undo, "H\nK"),
    (Undo, "H dep:b\nK\nB id:b"),
];

/// The writes between the first cut and the last, the last, what the paste
/// wrote and says, and the checks that refuse it.
type Cuts = (
    &'static [Step<'static>],
    Step<'static>,
    &'static str,
    Vec<C>,
    &'static str,
);

/// The pastes [`cuts_count`] judges.
fn cuts() -> Vec<Cuts> {
    let gone = |n| vec![C::DependentGone("b".into(), n)];
    let not = || C::Unrestored("b".into());
    let lost = |n| vec![C::DependentChanged("b".into(), n), not()];
    let (all, all_put) = ((Other, "H +x\nK +x"), "H +x\nK +x\nB id:b");
    let (none, none_put) = ((Other, " "), " \nB id:b");
    let (first, first_put) = ((Key, "H\nK"), "H dep:b\nK\nB id:b");
    let (held, held_put) = ((Key, "H +r\nK"), "H +r dep:b\nK\nB id:b");
    let (twin, twin_put) = ((Key, "K\nH"), "K\nH\nB id:b");
    let (kept, kept_put) = (
        (Other, "H dep:b\nK +x\nB id:b"),
        "H dep:b\nK +x\nB id:b\nC id:b",
    );
    vec![
        (OTHER, all, all_put, lost(2), ""),
        (OTHER, all, all_put, lost(1), "missing"),
        (OTHER, none, none_put, gone(2), ""),
        (OTHER, none, none_put, gone(1), "changed missing"),
        (SAME, all, all_put, lost(1), ""),
        (SAME, all, all_put, lost(2), "changed over"),
        (SAME, none, none_put, gone(1), ""),
        (SAME, none, none_put, gone(2), "changed over"),
        (UNSURE, all, all_put, lost(1), ""),
        (UNSURE, all, all_put, lost(2), ""),
        (UNSURE, all, all_put, lost(3), "changed over"),
        (UNSURE, all, all_put, vec![], "missing"),
        (UNSURE, held, held_put, lost(1), ""),
        (AGAIN, all, all_put, lost(1), ""),
        (UNDONE, all, all_put, lost(1), ""),
        (UNDONE, all, all_put, lost(2), "changed over"),
        // as the cut of another id left it
        (TWO, held, held_put, vec![], "missing"),
        // back to the words the first cut left it
        (REWORDED, first, first_put, vec![], ""),
        (UNSURE, first, first_put, vec![], ""),
        // gone, though a line holds its words
        (TYPED, twin, twin_put, gone(1), ""),
        (TYPED, twin, twin_put, gone(2), "changed over"),
        (TYPED, twin, twin_put, vec![], "changed missing"),
        // what the undo of a paste unlinked, once the cut is undone too
        (PASTED, kept, kept_put, vec![], ""),
    ]
}

/// Two cuts of lines with one id, each with the dependents it unlinked: the
/// paste says each dependent once, also one both cuts unlinked, of which a
/// write behind the list between them leaves it unsure.
fn cuts_count(files: &impl Fn(&[u8]) -> Files) {
    for (steps, last, wrote, said, refused) in cuts() {
        let mut clip = Clip::default();
        let mut now = files(b"H dep:b\nK\nB id:b");
        let steps = [&[(Key, "H\nK")], steps, &[last]].concat();
        let (mut depth, mut undone) = (0, 0);
        for (by, to) in &steps {
            let to = files(to.as_bytes());
            match by {
                Key => {
                    (depth, undone) = (depth + 1, 0);
                    clip = keyed(clip, [&now, &to], ([depth, 0], None));
                }
                Undo => {
                    (depth, undone) = (depth - 1, undone + 1);
                    let way = Some(crate::history::Way::Undo);
                    clip = keyed(clip, [&now, &to], ([depth, undone], way));
                }
                Other => clip.behind(&to),
            }
            now = to;
        }
        let got = refusals(&clip, [&now, &files(wrote.as_bytes())], &said);
        assert_eq!(got, refused, "{steps:?} {said:?}");
    }
}

/// `cut` after the list's own key blanked the dependent's row.
pub(super) fn blanked(cut: &Clip, files: &impl Fn(&[u8]) -> Files) -> Clip {
    let [h, blank] = [files(b"H"), files(b" ")];
    followed(cut.clone(), &[Some(0)], [&h, &blank], ([2, 0], None))
}

/// `blanked` after a key that put its line back elsewhere; after the undo of
/// that key; after that undo below a second such key, whose own undo the
/// list refused; and after both undos where the second key took the line out
/// again.
fn reopened(blanked: &Clip, files: &impl Fn(&[u8]) -> Files) -> [Clip; 4] {
    let undo = Some(crate::history::Way::Undo);
    let step = |clip: &Clip, [read, wrote]: [&[u8]; 2], stacks| {
        let files = [&files(read), &files(wrote)];
        followed(clip.clone(), &[Some(0)], files, stacks)
    };
    let [none, one, two]: [&[u8]; 3] = [b" ", b" \nH", b" \nH\nH"];
    let reopened = step(blanked, [none, one], ([3, 0], None));
    let undone = step(&reopened, [one, none], ([2, 1], undo));
    let more = step(&reopened, [one, two], ([4, 0], None));
    let refused = step(&more, [two, two], ([3, 0], undo));
    let first = step(&refused, [two, one], ([2, 1], undo));
    let taken = step(&reopened, [one, none], ([4, 0], None));
    let given = step(&taken, [none, one], ([3, 1], undo));
    let both = step(&given, [one, none], ([2, 2], undo));
    [reopened, undone, first, both]
}

/// `blanked` after a write behind the list `read`, and the undo that
/// writes `wrote`, its rows where `moved` puts them: it gives the
/// dependent back and forgets that write.
pub(super) fn given_back(
    blanked: &Clip,
    files: &impl Fn(&[u8]) -> Files,
    (read, wrote): (&[u8], &[u8]),
    moved: &Moved,
) -> Clip {
    let mut back = blanked.clone();
    back.behind(&files(read));
    let [read, wrote] = [files(read), files(wrote)];
    let undo = ([1, 1], Some(crate::history::Way::Undo));
    followed(back, moved, [&read, &wrote], undo)
}

/// A second delete of the line after the undo of its cut takes its
/// dependents again; the undo of a paste a step after the cut takes none,
/// as it gives back those the paste took. The line yanked or its copy,
/// yanked since, holds them then until the undo of the cut.
pub(super) fn taken_by_step(
    cut: &Clip,
    back: &Clip,
    files: &impl Fn(&[u8]) -> Files,
) {
    let [was, gone] = [files(b"B id:b\nH dep:b"), files(b"H")];
    let deleted = recorded(&was, &gone);
    let again =
        followed(back.clone(), &deleted, [&was, &gone], ([1, 0], None));
    let delete = (false, ([1, 0], None), &*deleted);
    let again = clip_after(again, delete, (&was, &gone), (b"B id:b", 0));
    assert_eq!(again.usable().count(), 1);
    let wrote = files(b"H dep:b\nB id:b");
    let paste = (true, ([3, 0], None), &[Some(0)][..]);
    let paste =
        clip_after(cut.clone(), paste, (&gone, &wrote), (b"B id:b", 0));
    let undo = Some(crate::history::Way::Undo);
    let undone = (false, ([2, 1], undo), &[Some(0), None][..]);
    let undone = clip_after(paste, undone, (&wrote, &gone), (b"B id:b", 0));
    assert_eq!(undone.links.len(), 1);
    let redo = Some(crate::history::Way::Redo);
    for (wrote, yanked) in [
        (&b"H dep:b\nB id:b"[..], (&b"B id:b"[..], 0)),
        (b"H dep:t1\nB id:t1", (b"B id:t1", 1)),
    ] {
        let wrote = files(wrote);
        // a key between the cut and the paste
        let paste = (true, ([3, 0], None), &[Some(0)][..]);
        let paste =
            clip_after(cut.clone(), paste, (&gone, &wrote), (b"B id:b", 0));
        let undone = (false, ([2, 1], undo), &[Some(0), None][..]);
        let mut undone = clip_after(paste, undone, (&wrote, &gone), yanked);
        assert_eq!((undone.links.len(), undone.usable().count()), (1, 1));
        // the undo of the cut ends it, as does a redo of the paste
        for (moved, files, stacks, usable) in [
            (&[Some(0)][..], [&gone, &gone], ([1, 2], undo), 1),
            (&[Some(1)], [&gone, &was], ([0, 3], undo), 0),
            (&[None, Some(0)], [&was, &gone], ([1, 2], redo), 1),
            (&[Some(0)], [&gone, &gone], ([2, 1], redo), 1),
            (&[Some(0)], [&gone, &wrote], ([3, 0], redo), 0),
        ] {
            undone = followed(undone, moved, files, stacks);
            assert_eq!(undone.usable().count(), usable, "{stacks:?}");
        }
    }
}

/// A paste links a line to an id a task holds, of the done file too, and
/// gives no line but a dependent it was owed a link to a task it put in.
pub(super) fn pastes_link_to_tasks(
    cut: &Clip,
    files: &impl Fn(&[u8]) -> Files,
) {
    let held = files(b"H\nK");
    let given = |wrote: &[u8]| {
        unowed(cut, (&held, &files(wrote)), &[Some(0), Some(1)])
    };
    assert_eq!(given(b"H dep:b\nK\nB id:b"), Vec::<usize>::new());
    assert_eq!(given(b"H dep:b\nK dep:b\nB id:b"), vec![1]);
    let done = |todo: &[u8]| [todo.to_vec(), b"x O id:o".to_vec()];
    let said = read(vec![C::Count(Count::Pasted(1, 1, 0))]);
    let moved = [Some(0), Some(1)];
    for (wrote, dead) in [
        (&b"H dep:b\nK dep:o\nB id:b"[..], vec![]),
        (b"H dep:b\nK dep:z\nB id:b", vec![b"z".to_vec()]),
    ] {
        let files = [done(b"H\nK"), done(wrote)];
        let short = unrelinked(cut, &said, (&files[0], &files[1]), &moved);
        assert_eq!(short, dead);
    }
}

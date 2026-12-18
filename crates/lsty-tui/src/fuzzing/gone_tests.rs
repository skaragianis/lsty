//! The checks of the `hints` property: what a paste says of a dependent a
//! write behind the list took out.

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
        let mut back = cut.clone();
        for links in &mut back.links {
            let undo = Some(crate::history::Way::Undo);
            links.follow(&moved, (&gone, &was), ([0, 1], undo));
        }
        back
    };
    let pasted = step(cut.clone(), true, &gone, &gone, b"B id:b");
    let same = (false, ([1, 0], None), &*rows_kept((&gone[0], &gone[0])));
    let yanked = clip_after(cut.clone(), same, (&gone, &gone), (b"H", 1));
    taken_by_step(&cut, &back, files);
    for cut in [back, pasted, yanked] {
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
    let rows: [Row<'_>; 7] = [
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
        // not an edit, a line the clipboard lacks, one that stays, or one
        // the write changed in more than its `dep:` tags
        ([was, b"H", b"C id:b"], None, &[]),
        ([was, b"B id:b\nH dep:b +r", b"B id:b"], None, &[]),
        ([was, b"B id:b\nH", b"B id:b"], None, &[]),
        ([was, b"H +r", b"B id:b"], Some(&[None, Some(0)]), &[]),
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
        assert_eq!(clip::gone(&cut, "b", &last), want, "{writes:?}");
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
    assert!(!clip::gone(&twin, "b", &files(b" ")));
    let mut done = cut.clone();
    done.behind(&[b" ".to_vec(), b"X".to_vec()]);
    assert!(!clip::gone(&done, "b", &files(b" ")));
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
    let gone: &[C] = &[C::DependentGone("b".into())];
    let changed =
        &[C::DependentChanged("b".into()), C::Unrestored("b".into())];
    let blanked = blanked(cut, files);
    // a write behind the list put two lines in done.txt
    let mut done_two = cut.clone();
    done_two.behind(&[b"H".to_vec(), b"A\nB".to_vec()]);
    // a write behind the list put a blank line and a task after it: a
    // blank line that moves is no reorder, but a row left blank makes it
    // unsure
    let mut wide = cut.clone();
    wide.behind(&files(b"H\n \nX"));
    // and one with two blank lines, a twin of which goes
    let mut blanks = cut.clone();
    blanks.behind(&files(b"H\n \n "));
    // a write behind the list twinned it, and one that put a line after it
    let mut twinned = cut.clone();
    twinned.behind(&files(b"H\nA"));
    let mut twice = cut.clone();
    twice.behind(&files(b"H\nH"));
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

/// `cut` after the list's own key blanked the dependent's row.
pub(super) fn blanked(cut: &Clip, files: &impl Fn(&[u8]) -> Files) -> Clip {
    stepped(cut, files, [b"H", b" "], ([2, 0], None))
}

/// `blanked` after a key that put its line back elsewhere; after the undo of
/// that key; after that undo below a second such key, whose own undo the
/// list refused; and after both undos where the second key took the line out
/// again.
fn reopened(blanked: &Clip, files: &impl Fn(&[u8]) -> Files) -> [Clip; 4] {
    let undo = Some(crate::history::Way::Undo);
    let step =
        |clip: &Clip, wrote, stacks| stepped(clip, files, wrote, stacks);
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

/// `clip` after a key that wrote the second of `wrote` over the first, its
/// first row where it was, and left the undo and redo stacks `stacks`.
fn stepped(
    clip: &Clip,
    files: &impl Fn(&[u8]) -> Files,
    wrote: [&[u8]; 2],
    stacks: ([usize; 2], Option<crate::history::Way>),
) -> Clip {
    let mut clip = clip.clone();
    let [read, wrote] = wrote.map(files);
    for links in &mut clip.links {
        links.follow(&[Some(0)], (&read, &wrote), stacks);
    }
    clip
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
    for links in &mut back.links {
        links.follow(moved, (&read, &wrote), undo);
    }
    back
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
    let mut again = back.clone();
    let deleted = recorded(&was, &gone);
    for links in &mut again.links {
        links.follow(&deleted, (&was, &gone), ([1, 0], None));
    }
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
    for (wrote, yanked) in [
        (&b"H dep:b\nB id:b"[..], (&b"B id:b"[..], 0)),
        (b"H dep:t1\nB id:t1", (b"B id:t1", 1)),
    ] {
        let wrote = files(wrote);
        let paste = (true, ([2, 0], None), &[Some(0)][..]);
        let paste =
            clip_after(cut.clone(), paste, (&gone, &wrote), (b"B id:b", 0));
        let undone = (false, ([1, 1], undo), &[Some(0), None][..]);
        let mut undone = clip_after(paste, undone, (&wrote, &gone), yanked);
        assert_eq!((undone.links.len(), undone.usable().count()), (1, 1));
        for links in &mut undone.links {
            links.follow(&[Some(1)], (&gone, &was), ([0, 2], undo));
        }
        assert_eq!(undone.usable().count(), 0);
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

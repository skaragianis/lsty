//! Pastes of two cut lines, which one dependent may wait for.

use super::{model_with, type_keys};
use crate::test_util::{Board, instant, press, todo_of, workdir};

/// The dependents of `A id:a` and `B id:b`, the keys after the cut of both,
/// where a `|` ends the day,
/// and the todo file and the message at the end.
const TWO_CUT: &[[&str; 4]] = &[
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>pup",
        "\n\nC dep:t003 dep:t004\nD\n2026-09-29 A id:a\n\
         2026-09-29 B id:b\n2026-09-29 A id:t003\n\
         2026-09-29 B id:t004\n",
        "pasted 2 tasks; relinked 1",
    ],
    [
        "C dep:b dep:a\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>pup",
        "\n\nC dep:t004 dep:t003\nD\n2026-09-29 A id:a\n\
         2026-09-29 B id:b\n2026-09-29 A id:t003\n\
         2026-09-29 B id:t004\n",
        "pasted 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>pu<C-r>up",
        "\n\nC dep:t003 dep:t004\nD\n2026-09-29 A id:a\n\
         2026-09-29 B id:b\n2026-09-29 A id:t003\n\
         2026-09-29 B id:t004\n",
        "pasted 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>puuup",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>GoB id:b<CR><Esc>puuGp",
        "\n\nC dep:t003 dep:b\nD\n2026-09-29 A id:a\n\
         2026-09-29 A id:t003\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>puuGp",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:b dep:a\n",
        "GoA id:a<CR><Esc>puuGp",
        "\n\nC dep:b dep:a\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    // two lines of one text, each with both links
    [
        "C dep:a dep:b\nC dep:a dep:b\n",
        "Gp",
        "\n\nC dep:a dep:b\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1, 2",
    ],
    // both cuts undone, and one of the links taken off
    [
        "C dep:a dep:b\n",
        "Pgg2yyuugg2jgTdep:a<CR>Gp",
        "A id:a\nB id:b\nC dep:b\nD\n2026-09-29 A id:t001\n\
         2026-09-29 B id:t002\n",
        "pasted 2 tasks",
    ],
    // one of the two cut, the other a copy: the link no cut took stays
    [
        "C dep:a dep:b\n",
        "ugg2yy:del 2<CR>Gp",
        "A id:a\n\nC dep:a dep:b\nD\n2026-09-29 A id:t001\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 2",
    ],
    [
        "C dep:a dep:b\n",
        "u:del 2<CR>Gp",
        "A id:a\n\nC dep:a dep:b\nD\n2026-09-29 A id:t001\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 2",
    ],
    // each waits for its own line, though both read alike
    [
        "C dep:a\nC dep:b\n",
        ":del 1<CR>GpuGp",
        "\n\n\nC dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; a dependent of a is gone",
    ],
    [
        "C dep:a\nC dep:b\n",
        ":del 2<CR>GpuGp",
        "\n\nC dep:a\n\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; a dependent of b is gone",
    ],
    [
        "C dep:a\nC dep:b\n",
        ":del 1<CR>GpuuGp",
        "\n\nC dep:a\nC dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1, 2",
    ],
    [
        "C dep:a\nC dep:b\n",
        ":del 2<CR>GpuuGp",
        "\n\nC dep:a\nC dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1, 2",
    ],
    [
        "C dep:a\nC dep:b\n",
        "GoA id:a<CR><Esc>:del 2<CR>GpuGp",
        "\n\nC dep:t002\n\nD\n2026-09-29 A id:a\n\
         2026-09-29 A id:t002\nB id:b\n",
        "pasted 2 tasks (1 task moved); relinked 1; a dependent of b is gone",
    ],
    // one of the two pasted: the link on the other stays off, also redone
    [
        "C dep:a dep:b\n",
        "uggyy:del 1,2<CR>Gp",
        "\n\nC dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "uggyy:del 1,2<CR>Gpu<C-r>",
        "\n\nC dep:a\nD\nA id:a\n",
        "redid: moved 1 task; relinked 1",
    ],
    // and when a task has the other's id again
    [
        "C dep:a dep:b\n",
        "uggyy:del 1,2<CR>GoB id:b<CR><Esc>Gp",
        "\n\nC dep:a\nD\n2026-09-29 B id:b\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
    // a link the person took off again since the cut
    [
        "C dep:a dep:b\n",
        "GoA id:a<CR><Esc>gggtdep:a<CR>gTdep:a<CR>Gp",
        "\n\nC dep:b\nD\n2026-09-29 A id:a\n2026-09-29 A id:t001\n\
         B id:b\n",
        "pasted 2 tasks (1 task moved); relinked 1",
    ],
    // cut one after the other, in either order, one of them pasted or both
    [
        "C dep:a dep:b\n",
        "ugg2yy:del 1<CR>:del 1<CR>Gp",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:b dep:a\n",
        "ugg2yy:del 2<CR>:del 1<CR>Gp",
        "\n\nC dep:b dep:a\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "uggyy:del 1<CR>:del 1<CR>Gp",
        "\n\nC dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
    [
        "dep:a dep:b 2026-01-01 Foo\n",
        "ugg2yy:del 1<CR>:del 1<CR>Gp",
        "\n\ndep:a dep:b 2026-01-01 Foo\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    // the short line has the later cut go first, which puts its own link in
    [
        "S dep:b\nC dep:b dep:a k some longer words\n",
        "ugg2yy:del 2<CR>:del 1<CR>Gp",
        "\n\nS dep:b\nC dep:b dep:a k some longer words\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1, 2",
    ],
    // both cuts undone, the lines yanked, and both cut again by a redo
    [
        "C dep:a dep:b\n",
        "udddduuggVjy<C-r><C-r>Gp",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C dep:a dep:b\n",
        "ujddggdduuggVjy<C-r><C-r>Gp",
        "\n\nC dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    // a link the person took off between, and a word added
    [
        "C dep:a dep:b\n",
        "uggyy:del 1<CR>gg:untag 2 dep:b<CR>Gp",
        "\nB id:b\nC dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    [
        "C dep:a dep:b\n",
        "ugg2yy:del 1<CR>:del 1<CR>ggA z<CR>Gp",
        "\n\nC z\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; 1 changed since; dep:a not restored; \
         1 changed since; dep:b not restored",
    ],
    // links the person took off and put on again keep their new order
    [
        "C dep:a dep:b dep:zz\n",
        "uggyy:del 1<CR>:untag 2 dep:b<CR>:tag 2 dep:b<CR>Gp",
        "\nB id:b\nC dep:zz dep:b dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    // also in a line that quotes, with the link back where it was
    [
        "2026-01-01 C `q` dep:a dep:x k\nX id:x\n",
        "uggyy:del 1<CR>:untag 2 dep:x<CR>:tag 2 dep:x<CR>Gp",
        "\nB id:b\n2026-01-01 C `q` dep:a dep:x k\nX id:x\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    [
        "(A) dep:b  dep:x\t`q` dep:a\n",
        "uggyy:del 1<CR>:untag 2 dep:b<CR>Gp",
        "\nB id:b\n(A)  dep:x\t`q` dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    // but not where a gap in front, or a link put there, makes the
    // priority text
    [
        "(A) C dep:a\n",
        "uggyy:del 1<CR>GkI<Home> <CR>Gp",
        "\nB id:b\n (A) C\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    [
        "(A) C dep:a\nX id:x\n",
        "uggyy:del 1<CR>GkkI<Home>dep:x <End><CR>Gp",
        "\nB id:b\ndep:x (A) C\nX id:x\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    // nor where a word changed behind a link that keeps it text
    [
        "dep:x dep:a (A) C\nX id:x\n",
        "uggyy:del 1<CR>GkkI<End>q<CR>Gp",
        "\nB id:b\ndep:x (A) Cq\nX id:x\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    // and one taken off that no cut took stays off
    [
        "C dep:b dep:a\n",
        "uggyy:del 2<CR>GkgTdep:a<CR>Gp",
        "A id:a\n\nC\nD\n2026-09-29 A id:t001\n",
        "pasted 1 task",
    ],
    // of two cuts that left the line alike but for links, the one that left
    // it as it is puts the link where it was
    [
        "dep:a C dep:b\n",
        "uggyy:del 1<CR>GoA id:a<CR><Esc>:tag 2 dep:a<CR>\
         :untag 2 dep:b<CR>:del 4<CR>:tag 2 dep:b<CR>Gp",
        "\nB id:b\ndep:a C dep:b\nD\nA id:a\n\n",
        "moved 1 task; relinked 2",
    ],
    // a date in front that no cut of the paste put there stays, also where
    // another cut may have: the person's, where no cut would put one, or of
    // a day that is not the cut's
    [
        "dep:b dep:a 2026-01-01 Foo\n",
        "uggjyy:del 2<CR>:del 1<CR>GoN id:n<CR><Esc>gggtdep:n<CR>Gp",
        "\n\n2026-09-29 2026-01-01 Foo dep:n\nD\n2026-09-29 N id:n\nB id:b\n",
        "moved 1 task; 1 changed since; dep:b not restored",
    ],
    [
        "dep:a dep:zz dep:b 2026-01-01 Foo\n",
        "uggyy:del 1<CR>:untag 2 dep:zz<CR>GkI2026-09-29 <CR>Gp",
        "\nB id:b\n2026-09-29 dep:b 2026-01-01 Foo\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    [
        "dep:x dep:a 2026-01-01 Foo\nX id:x\n",
        "uggyy:del 1<CR>GkkI<Home><Del><Del><Del><Del><Del><Del>2020-05-05 <CR>Gp",
        "\nB id:b\n2020-05-05 2026-01-01 Foo\nX id:x\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    // that date is of the day of its cut, whatever the day of the paste, also
    // where a later cut found it there; another the person put is not
    [
        "dep:a dep:b 2026-01-01 Foo\n",
        "ugg2yy:del 1<CR>:del 1<CR>|Gp",
        "\n\ndep:a dep:b 2026-01-01 Foo\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "X id:x\ndep:a dep:b 2026-01-01 Foo\n",
        "ugg2yy:del 1<CR>:del 1<CR>GoB id:b<CR><Esc>:tag 2 dep:b dep:x<CR>\
         :del 4<CR>|Gp",
        "\n\nX id:x\n2026-09-29 2026-01-01 Foo dep:b dep:x dep:a\nD\n\
         A id:a\nB id:b\n\n",
        "moved 2 tasks; relinked 2",
    ],
    [
        "X id:x\ndep:a dep:b 2026-01-01 Foo dep:x\n",
        "ugg3yy:del 1<CR>:del 1<CR>|:del 1<CR>|Gp",
        "\n\n\ndep:a dep:b 2026-01-01 Foo dep:x\nD\n\
         A id:a\nB id:b\nX id:x\n",
        "moved 3 tasks; relinked 1",
    ],
    [
        "dep:a dep:b 2026-01-01 Foo\n",
        "ugg2yy:del 1<CR>:del 1<CR>|ggI<Home><Del><Del><Del><Del><Del>\
         <Del><Del><Del><Del><Del>2026-09-30<CR>Gp",
        "\n\n2026-09-30 2026-01-01 Foo\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; 1 changed since; dep:a not restored; \
         1 changed since; dep:b not restored",
    ],
    [
        "dep:a dep:b 2026-01-01 Foo\n",
        "ugg2yy:del 1<CR>ggjI<Home>2026-09-15 <CR>:del 1<CR>Gp",
        "\n\n2026-09-15 dep:b 2026-01-01 Foo\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; 1 changed since; dep:a not restored",
    ],
    [
        "dep:a dep:b 2026-01-01 Foo dep:c\n",
        "ugg2yy:del 1<CR>ggjI<Home>2026-09-29 <CR>:del 1<CR>Gp",
        "\n\n2026-09-29 dep:b 2026-01-01 Foo dep:c\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; 1 changed since; dep:a not restored",
    ],
    [
        "dep:a dep:b dep:x 2026-01-01 Foo\nX id:x\n",
        "ugg2yy:del 1<CR>:del 3<CR>ggjI<Home>2026-09-29 <CR>:del 1<CR>Gp",
        "\n\n2026-09-29 dep:b 2026-01-01 Foo\n\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1; 1 changed since; dep:a not restored",
    ],
    [
        "dep:a dep:x 2026-01-01 Foo\nX id:x\n",
        "uggyy:del 1<CR>ggjI<Home>2026-09-29 <CR>:del 3<CR>Gp",
        "\nB id:b\n2026-09-29 2026-01-01 Foo\n\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    [
        "X id:x\ndep:a dep:x 2026-01-01 Foo dep:b\n",
        "ugg2yy:del 1<CR>:del 1<CR>:del 1<CR>Gp",
        "\n\n\n2026-09-29 2026-01-01 Foo\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; 1 changed since; dep:a not restored; \
         1 changed since; dep:b not restored",
    ],
    // of more cuts, the day is that of any of them
    [
        "X id:x\ndep:a dep:b dep:x 2026-01-01 Foo\n",
        "ugg3yy:del 1<CR>:del 1<CR>:del 1<CR>Gp",
        "\n\n\ndep:a dep:b dep:x 2026-01-01 Foo\nD\n\
         A id:a\nB id:b\nX id:x\n",
        "moved 3 tasks; relinked 1",
    ],
    // a link right before a tab is one all the same
    [
        "C dep:a dep:a\tdep:b Foo dep:a\n",
        "ugg2yy:del 1<CR>:del 1<CR>Gp",
        "\n\nC dep:a dep:a\tdep:b Foo dep:a\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    // a link in front of such a text changed for another: no cut of either
    // can be made, and the words say that they are one
    [
        "dep:x dep:a 2026-01-01 Foo\nX id:x\nZ id:z\n",
        "uggyy:del 1<CR>GkkkI<Home><Del><Del><Del><Del><Del><Del>dep:z <End><CR>Gp",
        "\nB id:b\ndep:z 2026-01-01 Foo dep:a\nX id:x\nZ id:z\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    // neither a blank that goes with the link cut nor one moved from one side
    // of a link to the other makes it another line
    [
        "dep:b dep:a \nCc id:c\n",
        "uggdd:replace 2 dep:b dep:c<CR>Gp",
        "\nB id:b\ndep:b dep:c dep:a\nCc id:c\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    [
        "dep:a    dep:b\nCc id:c\n",
        "uggddjI<Home><Del><Del><Del><End>    dep:c<CR>Gp",
        "\nB id:b\ndep:b    dep:c dep:a\nCc id:c\nD\nA id:a\n",
        "moved 1 task; relinked 2",
    ],
    // a quoted `dep:` is text: it is no link, and changed it stays so
    [
        "C `x dep:a y` dep:a\n",
        "Gp",
        "\n\nC `x dep:a y` dep:a\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C `x dep:b y` dep:a dep:b\n",
        "ugg2yy:del 1<CR>:del 1<CR>Gp",
        "\n\nC `x dep:b y` dep:a dep:b\nD\nA id:a\nB id:b\n",
        "moved 2 tasks; relinked 1",
    ],
    [
        "C `x dep:z y` dep:a\n",
        "uggyy:del 1<CR>:replace 2 C `x dep:w y`<CR>Gp",
        "\nB id:b\nC `x dep:w y`\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    [
        "C dep:a dep:z:1\n",
        "uggyy:del 1<CR>:replace 2 C dep:w:1<CR>Gp",
        "\nB id:b\nC dep:w:1\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    [
        "C dep: dep:a\n",
        "uggyy:del 1<CR>:replace 2 C<CR>Gp",
        "\nB id:b\nC\nD\nA id:a\n",
        "moved 1 task; 2 changed since; dep:a not restored",
    ],
    // one write leaves both, one of them with the link given back
    [
        "C dep:a dep:z\nE dep:a\n",
        "GoA id:a<CR><Esc>:tag 2 dep:a<CR>:tag 1,2 +q<CR>Gp",
        "\n\nC dep:z +q\nE dep:a +q\nD\n2026-09-29 A id:a\n\
         2026-09-29 A id:t001\nB id:b\n",
        "pasted 2 tasks (1 task moved); 1 changed since; dep:a not restored",
    ],
    // where the text would become a date, the link goes at the end
    [
        "dep:b 2026-01-01 Foo dep:a\n",
        "uggyy:del 1,2<CR>Gp",
        "\n\n2026-09-29 2026-01-01 Foo dep:a\nD\nA id:a\n",
        "moved 1 task; relinked 1",
    ],
];

// A dependent of two cut lines waits for each as pasted, copied or moved,
// also after an undo, whatever the order of its links, and for none that is
// not.
#[test]
fn a_dependent_of_two_cut_lines_waits_for_both_as_pasted() {
    for [waits, typed, file, said] in TWO_CUT {
        let dir = workdir(format!("A id:a\nB id:b\n{waits}D\n"));
        let board = Board::default();
        let mut model = model_with(dir.path(), &board);
        board.take(&press(&mut model, "2dd"));
        let days = ["2026-09-29", "2026-09-30", "2026-10-01"];
        for (typed, day) in typed.split('|').zip(days) {
            let then = instant(&format!("{day}T09:00:00Z"));
            model.deps.now = Box::new(move || then);
            type_keys(&mut model, &board, typed);
        }
        assert_eq!(todo_of(dir.path()), *file, "{waits:?} {typed}");
        assert_eq!(model.message.text(), Some(*said), "{waits:?} {typed}");
    }
}

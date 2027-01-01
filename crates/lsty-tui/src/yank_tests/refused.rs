//! The dependents of cuts whose undo is refused, and of those made while the
//! last yank owes the text of a refused step.

use super::{Counted, OutsideEdit, THREE};

const THREE_MOVED: &str = "\nH dep:a\nI dep:a\nJ dep:a\nD\nA id:a\n";
/// A task on a loop with its dependent, beside one on none.
const LOOSE: &str = "A id:a dep:b\nB id:b dep:a\nC dep:a\nD\n";
/// An edit that puts back what another changed.
const WORDED: (&str, Option<&str>) =
    ("A w id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n", None);
/// A link that is loose, which the last of two writes closes a loop through.
const LEFT_OFF: OutsideEdit = (
    &[
        ("\nB id:b dep:d\nC id:c\nD id:d\nE\n", None),
        ("\nB id:b dep:c\nC id:c\nD id:d\nE\n", None),
    ],
    "\nB id:b dep:c\nC id:c\nD id:d\nE\nA id:a dep:b\n",
    "moved 1 task; 2 → 5 → 1 → 2 would be a dependency cycle; \
     dep:a not restored",
);

/// A done task of no words: a cut takes it out of done.txt too.
const EMPTY: &str = "x 2026-09-01 pri:B\n";
/// A list with that task above two that are awaited.
const EMPTY_ONCE: &str = "A id:a\nx 2026-09-01 pri:B\nB dep:a\nC id:c\n\
    S dep:c\nR dep:z\nZ id:z\n";
const EMPTY_TWICE: &str =
    "R dep:z\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nZ id:z\n";

/// Rows as in [`super::COUNTED_EDITS`].
pub(super) const REFUSED_EDITS: &[Counted] = &[
    // two lines of one id go in as copies, and the links go to the last:
    // with all undone, a paste gives none of them back again
    (
        "A id:a\nB id:a\nH dep:a\nZ\n",
        "Vjy",
        &[
            (
                "",
                ":del 2<CR>:del 1<CR>GoX id:a<CR><Esc>GpGkyyuuuGp",
                (
                    &[],
                    "A id:a\n\nH dep:a\nZ\n2026-09-29 B id:t002\n",
                    "moved 1 task",
                ),
            ),
            (
                "",
                ":del 2<CR>:del 1<CR>GoX id:a<CR><Esc>GpGkyyuuu\
                 :untag 2 dep:a<CR>Gp",
                (
                    &[],
                    "A id:a\n\nH\nZ\n2026-09-29 B id:t002\n",
                    "moved 1 task",
                ),
            ),
            // the first moves, and the links go to it, not to the copy
            (
                "",
                ":del 1<CR>:del 1<CR>Gp",
                (
                    &[],
                    "\n\nH dep:a\nZ\nA id:a\n2026-09-29 B id:t001\n",
                    "pasted 2 tasks (1 task moved); relinked 1",
                ),
            ),
        ],
    ),
    // the links of a cut whose undo is refused wait for its own line, past
    // the steps refused before it that lost others
    (
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD dep:x\nX id:x\n",
        "ggyy",
        &[
            (
                ":del 1<CR>:del 5<CR>",
                "uuGp",
                (
                    &[("\nH\nIq\nJ\nDq\n\n", None)],
                    "\nH dep:a\nIq\nJ dep:a\nDq\n\nX id:x\nA id:a\n",
                    "moved 2 tasks; relinked 1, 3; \
                     a dependent of x changed since; dep:x not restored; \
                     a dependent of a changed since; dep:a not restored",
                ),
            ),
            // one changed and put back between is as the refused undo
            // finds it
            (
                ":del 1<CR>:del 5<CR>\nu\n",
                "uGp",
                (
                    &[
                        ("\nH\nIq\nJ\nDq\n\n", None),
                        ("\nH\nIq\nJ r\nDq\n\n", None),
                        ("\nH\nIq\nJ\nDq\n\n", None),
                    ],
                    "\nH dep:a\nIq\nJ dep:a\nDq\n\nX id:x\nA id:a\n",
                    "moved 2 tasks; relinked 1, 3; \
                     a dependent of x changed since; dep:x not restored; \
                     a dependent of a changed since; dep:a not restored",
                ),
            ),
            // also a cut made when the first was refused already
            (
                ":del 6<CR>\nu:del 1<CR>",
                "uGp",
                (
                    &[
                        ("A id:a\nH dep:a\nI dep:a\nJ dep:a\nDq\n\n", None),
                        ("\nH\nIq\nJ\nDq\n\n", None),
                    ],
                    "\nH dep:a\nIq\nJ dep:a\nDq\n\nX id:x\nA id:a\n",
                    "moved 2 tasks; relinked 1, 3; \
                     a dependent of x changed since; dep:x not restored; \
                     a dependent of a changed since; dep:a not restored",
                ),
            ),
        ],
    ),
    (
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD dep:x\nX id:x\nE dep:y\nY \
         id:y\n",
        "ggyy",
        &[(
            ":del 1<CR>:del 5<CR>:del 6<CR>",
            "uuuGp",
            (
                &[("\nH\nIq\nJ\nDq\n\nEq\n\n", None)],
                "\nH dep:a\nIq\nJ dep:a\nDq\n\nEq\n\nY id:y\nX id:x\nA id:a\n",
                "moved 3 tasks; relinked 1, 3; \
                 a dependent of y changed since; dep:y not restored; \
                 a dependent of x changed since; dep:x not restored; \
                 a dependent of a changed since; dep:a not restored",
            ),
        )],
    ),
    // one of two lines that read alike is written on, and put back between:
    // both stand where they stood
    (
        "A id:a\nB id:b\nC dep:a\nC\nD dep:a\nE dep:b\n",
        "",
        &[(
            ":del 1<CR>:append 2 w<CR>\n:del 1<CR>",
            "uuuGp",
            (
                &[
                    ("\nB id:b\nC\nC\nD\nE dep:b\n", None),
                    ("\n\nC\nC\nD q\nE q\n", None),
                ],
                "\n\nC dep:a\nC\nD q\nE q\nB id:b\nA id:a\n",
                "moved 2 tasks; relinked 1; a dependent of b changed since; \
                 dep:b not restored; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // one of two lines that read alike is written on twice, and the first
    // write is dropped before the second: no telling which of them stands
    (
        "A id:a\nB\nC dep:a\nD dep:a\nC dep:a\n",
        "",
        &[(
            ":del 1<CR>:append 2 x<CR>:append 2 x<CR>u",
            "u<C-r>uGp",
            (
                &[("B\nC\nC\n", None)],
                "B\nC\nC\nC x x\nA id:a\n",
                "moved 2 tasks; a dependent of a is gone; \
                 2 dependents of a changed since; dep:a not restored",
            ),
        )],
    ),
    // two cuts undone and redone, and refused out of turn: a line whose last
    // write is undone is told from its twins by what the undo left
    (
        "A id:a\nB id:b\nC dep:a\nC dep:a +p\nC dep:b\nC\nE\n",
        "dd",
        &[(
            "ggdd:untag 2 +p<CR>uuu<C-r><C-r>",
            "uu<C-r>Gp",
            (
                &[("C\n\nC\n\nC\nC +p\nC q\nC\nE\n", None)],
                "C\n\nC\n\nC\nC dep:a +p\nC q\nC\nE\nB id:b\nA id:a\n",
                "moved 2 tasks; relinked 4; a dependent of b changed since; \
                 dep:b not restored; a dependent of a changed since; dep:a \
                 not restored",
            ),
        )],
    ),
    // a dropped redo wrote the words a dependent had: it may be either line
    (
        "A id:a\nC +p\nC dep:a\nM +p\nD dep:a\nE\n",
        "dd",
        &[(
            ":untag 1,3 +p<CR>Gpuuu<C-r><C-r>\nuu",
            "<C-r>Gp",
            (
                &[
                    ("M\n\nC\nC\nC q\nM\nD q\nE\n", None),
                    ("M\n\nC\nC\nC q\nM\nD q\nE r\n", None),
                ],
                "M\n\nC\nC\nC q\nM\nD q\nE r\nC +p\nM +p\nA id:a\n",
                "moved 3 tasks; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // one of two lines that read alike is taken out between: no telling which
    (
        "A id:a\nB id:b\nE dep:b\nK\nC dep:a\nC\n",
        "ggVjy",
        &[(
            ":del 1<CR>:append 3 w<CR>\n:del 1<CR>",
            "uuuGp",
            (
                &[
                    ("\nB id:b\nE dep:b\nK w\nC\n", None),
                    ("\n\nE q\nK q\nC\n", None),
                ],
                "\n\nE q\nK q\nC\nB id:b\nK\nA id:a\n",
                "moved 3 tasks; a dependent of b changed since; \
                 dep:b not restored; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // the lines with one id cut in turn: each paste has the links of the
    // cuts whose lines are lost, and no others
    (
        THREE,
        "ggyy",
        &[
            // the first is back in the list
            (
                ":del 1<CR>GoA2 id:a<CR><Esc>:tag 1,4 dep:a<CR>:del 5<CR>",
                "uuuuGp",
                (
                    &[("A id:a\nH\nIq\nJ\nDq\n\n", None)],
                    "A id:a\nH dep:t001\nIq\nJ\nDq\n\n\
                     2026-09-29 A2 id:t001\n",
                    "pasted 1 task; relinked 2; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                ":del 1<CR>\nu\n:tag 2 dep:a<CR>:del 1<CR>",
                "uuGp",
                (
                    &[
                        ("A id:a\nH\nIq\nJ\nD\n", None),
                        ("A2 id:a\nH\nIq\nJ\nD\n", None),
                        ("\nHq\nIq\nJ\nD\n", None),
                    ],
                    "\nHq\nIq\nJ\nD\nA2 id:a\n",
                    "moved 1 task; a dependent of a changed since; \
                     dep:a not restored",
                ),
            ),
            // a paste after each refused undo, itself undone
            (
                ":del 1<CR>GoA2 id:a<CR><Esc>:tag 1,4 dep:a<CR>:del 5<CR>\
                 GoA3 id:a<CR><Esc>:tag 3 dep:a<CR>:del 5<CR>",
                "uGpuuuGp",
                (
                    &[("\nH\nIq\nJq\nDq\n\n\n", None)],
                    "\nH\nIq\nJq\nDq\n\n\n2026-09-29 A3 id:a\n",
                    "moved 1 task; a dependent of a changed since; \
                     dep:a not restored",
                ),
            ),
            (
                ":del 1<CR>GoA2 id:a<CR><Esc>:tag 1,4 dep:a<CR>:del 5<CR>\
                 GoA3 id:a<CR><Esc>:tag 3 dep:a<CR>:del 5<CR>",
                "uGpuuuGpuuuGp",
                (
                    &[("\nH\nIq\nJq\nDq\n\n\n", None)],
                    "\nH dep:a\nIq\nJq\nDq\n\n\n2026-09-29 A2 id:a\n",
                    "moved 1 task; relinked 1; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            // cut again by a redo, once the first cut's own undo is refused
            (
                ":append 5 w<CR>:del 1<CR>u\nu<C-r>",
                "uGp",
                (
                    &[
                        ("A id:a\nH dep:a\nI dep:a\nJ dep:a\nD w q\n", None),
                        ("\nH\nI q\nJ\nD w q\n", None),
                    ],
                    "\nH dep:a\nI q\nJ dep:a\nD w q\nD\nA id:a\n",
                    "moved 2 tasks; relinked 1, 3; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            // after a refused undo of a step that took a link off too
            (
                ":untag 3 dep:a<CR>:del 1<CR>",
                "uu:del 1<CR>Gp",
                (
                    &[("\nH\nI q\nJ\nD\n", None)],
                    "\nH dep:a\nI q\nJ dep:a\nD\nA id:a\n",
                    "moved 1 task; relinked 1, 3",
                ),
            ),
        ],
    ),
    // the edit that takes the link off again moves the other dependent
    (
        THREE,
        "",
        &[(
            ":del 1<CR>GoX id:a<CR><Esc>:tag 1,2 dep:a<CR>",
            "uuuGp",
            (
                &[(
                    "New\n\nH dep:a\nI dep:a q\nJ\nD\n2026-09-29 X id:a\n",
                    None,
                )],
                "New\n\nH dep:a\nI dep:a q\nJ dep:a\nD\nA id:a\n",
                "moved 1 task; relinked 4",
            ),
        )],
    ),
    // a dependent whose edit is refused first
    (
        THREE,
        "",
        &[(
            ":del 1<CR>:append 1 w<CR>",
            "uuGp",
            (
                &[("\nH\nI q\nJ\nD\n", None)],
                "\nH dep:a\nI q\nJ dep:a\nD\nA id:a\n",
                "moved 1 task; relinked 1, 3; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // a dependent itself cut between two refused undos
    (
        "A id:a\nH dep:a\nB id:b\nI dep:b\nJ dep:b dep:a\nD\n",
        "",
        &[(
            ":del 1<CR>GoX id:a<CR><Esc>:tag 4 dep:a<CR>:del 1<CR>",
            "uuuuGp",
            (
                &[(
                    "\n\nB id:b\nI dep:b\nJ dep:b dep:a q\nD\n\
                     2026-09-29 X id:a\n",
                    None,
                )],
                "\nH dep:a\nB id:b\nI dep:b\nJ dep:b dep:a q\nD\nA id:a\n",
                "moved 1 task; relinked 1",
            ),
        )],
    ),
    // a loop refuses the undo after one that lost a line
    (
        "A id:a\nB id:b dep:a\nD\nE\n",
        "",
        &[(
            ":untag 2 dep:a<CR>:append 3 w<CR>",
            "uuGp",
            (
                &[("A id:a dep:b\nB id:b\nD w q\nE\n", None)],
                "A id:a dep:b\nB id:b\nD w q\nE\nD\n",
                "moved 1 task",
            ),
        )],
    ),
    // the links of a cut whose undo a loop refuses: the paste leaves off those
    // that would be on a loop, each said with it, and gives the others
    (
        LOOSE,
        "dd",
        &[
            (
                "",
                "uGp",
                (
                    &[],
                    "\nB id:b\nC dep:a\nD\nA id:a dep:b\n",
                    "moved 1 task; relinked 2; 1 → 4 → 1 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
            (
                "",
                "u<Esc>P",
                (
                    &[],
                    "\nA id:a dep:b\nB id:b\nC dep:a\nD\n",
                    "moved 1 task; relinked 3; 2 → 1 → 2 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
            // past a write of one's own
            (
                "",
                "u:append 3 w<CR>Gp",
                (
                    &[],
                    "\nB id:b\nC dep:a\nD w\nA id:a dep:b\n",
                    "moved 1 task; relinked 2; 1 → 4 → 1 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
            // which the history and the next paste take along
            (
                "",
                "uGpu<C-r>",
                (
                    &[],
                    "\nB id:b\nC dep:a\nD\nA id:a dep:b\n",
                    "redid: moved 1 task; relinked 2",
                ),
            ),
            (
                "",
                "uGpuGp",
                (
                    &[],
                    "\nB id:b\nC dep:a\nD\nA id:a dep:b\n",
                    "moved 1 task; relinked 2; 1 → 4 → 1 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
            // and the paste after it has none
            (
                "",
                "uGpp",
                (
                    &[],
                    "\nB id:b\nC dep:a\nD\nA id:a dep:b\n\
                     2026-09-29 A dep:b id:t001\n",
                    "pasted 1 task",
                ),
            ),
        ],
    ),
    (
        LOOSE,
        "ggyy",
        &[
            // cut after the yank that is pasted
            (
                "",
                "dduGp",
                (
                    &[],
                    "\nB id:b\nC dep:a\nD\nA id:a dep:b\n",
                    "moved 1 task; relinked 2; 1 → 4 → 1 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    (
        "A id:a dep:b dep:e\nB id:b dep:a\nC dep:a\nE id:e dep:a\n",
        "dd",
        &[
            // one loop named, the other by its row
            (
                "",
                "uGp",
                (
                    &[],
                    "\nB id:b\nC dep:a\nE id:e\nA id:a dep:b dep:e\n",
                    "moved 1 task; relinked 2; 1 → 4 → 1 would be a \
                     dependency cycle; 3 would be on one too; dep:a not \
                     restored",
                ),
            ),
        ],
    ),
    (
        "A id:a dep:q\nB id:b dep:a\nC dep:a\n",
        "dd",
        &[
            // through the done file
            (
                "",
                "uGp",
                (
                    &[("\nB id:b\nC\n", Some("x 2026-09-01 Q id:q dep:b\n"))],
                    "\nB id:b\nC dep:a\nA id:a dep:q\n",
                    "moved 1 task; relinked 2; 1 → 3 → 4 → 1 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    (
        "A id:a dep:b\nB id:b\nH id:h dep:a\nD\n",
        "dd",
        &[
            // of a loop broken since
            (
                "",
                "u:undep 1 on 2<CR>Gp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b\nH id:h dep:a\nD\nA id:a dep:b\n",
                    "moved 1 task; relinked 2",
                ),
            ),
            // of a paste whose redo a loop refuses
            (
                "Gpu",
                "<C-r>Gp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 4 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
            // and of each paste after that, until one puts it back
            (
                "Gpu",
                "<C-r>GpuGp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 4 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
            (
                "Gpu",
                "<C-r>GpuGpuGp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 4 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
            (
                "Gpu",
                "<C-r>Gpu<C-r>uGp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 4 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
            (
                "Gpu",
                "<C-r>Gpu:del 3<CR>Gp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\n\nA id:a dep:b\n",
                    "moved 1 task; 2 → 3 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
            (
                "Gpu",
                "<C-r>Gpu:undep 1 on 2<CR>GpuuGp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 4 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
            (
                "u:replace 1 N<CR>uggyy:del 1<CR>Gpu",
                "<C-r>GpuGp",
                (
                    &[("\nB id:b dep:h\nH id:h\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 4 → 1 → 2 would be a dependency \
                     cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    // a yank taken before the paste is undone has the link as loose
    (
        "A id:a dep:b\nB id:b\nC id:c dep:a\nD id:d dep:a\nE\n",
        "ggdd",
        &[
            ("Gpu\n<C-r>Gpyyu", "Gp", LEFT_OFF),
            ("Gpu\n<C-r>GpVyu", "Gp", LEFT_OFF),
            ("Gpu\n<C-r>Gpyyu<C-r>u", "Gp", LEFT_OFF),
            ("Gpu\n<C-r>Gpyy:del 5<CR>uu", "Gp", LEFT_OFF),
            ("Gpu\n<C-r>GpyyuGpyyu", "Gp", LEFT_OFF),
            // the cut itself is refused, and has the link the paste left off
            (
                "Gpu\n<C-r>Gpkdduu",
                "uGp",
                (
                    LEFT_OFF.0,
                    "\nB id:b dep:c\nC id:c\nD id:d dep:a\nE\nA id:a dep:b\n",
                    "moved 1 task; relinked 3; 2 → 5 → 1 → 2 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    (
        "A id:a dep:b\nB id:b\nH id:h dep:a\nJ id:j\nD\n",
        "ggdd",
        &[
            // an undone cut of it later than the refused paste
            (
                "Gpu",
                "<C-r>GoX id:a<CR><Esc>:tag 2 dep:a<CR>:del 5<CR>uuuGp",
                (
                    &[("\nB id:b dep:h\nH id:h\nJ id:j\nD\n", None)],
                    "\nB id:b dep:h\nH id:h\nJ id:j\nD\nA id:a dep:b\n",
                    "moved 1 task; 2 → 5 → 1 → 2 would be a dependency cycle; \
                     dep:a not restored",
                ),
            ),
            // a line given one that is loose and one that is not
            (
                "Gpu\n<C-r>\nGoX id:a<CR><Esc>:tag 3 dep:a<CR>:del 5<CR>Gpyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n\n", None),
                    ],
                    "\nB id:b dep:h\nH id:h\nJ dep:a id:j\nD\n\nA id:a dep:b\n",
                    "moved 1 task; relinked 3; 2 → 5 → 1 → 2 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
            (
                "Gpu\n<C-r>\nGoX id:a<CR><Esc>:tag 3 dep:a<CR>:del 5<CR>Gpyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b dep:j\nH id:h\nJ id:j\nD\n\n", None),
                    ],
                    "\nB id:b dep:j\nH id:h\nJ id:j\nD\n\n",
                    "3 → A → 1 → 3 would be a dependency cycle — \
                     use :undep 1 on 3 first",
                ),
            ),
            (
                "GoX id:a<CR><Esc>:tag 3 dep:a<CR>:del 5<CR>Gpyyuuuu\nu\n\
                 <C-r><C-r><C-r>",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n\n", None),
                    ],
                    "\nB id:b dep:h\nH id:h\nJ dep:a id:j\nD\n\nA id:a dep:b\n",
                    "moved 1 task; relinked 3; 2 → 5 → 1 → 2 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
            // one that is loose, put on again and cut anew
            (
                "Gpu\n<C-r>\nGoX id:a<CR><Esc>:tag 2 dep:a<CR>:del 5<CR>Gpyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n\n", None),
                    ],
                    "\nB id:b dep:h\nH id:h\nJ id:j\nD\n\n",
                    "2 → A → 1 → 2 would be a dependency cycle — \
                     use :undep 1 on 2 first",
                ),
            ),
            // loose by the first of two cuts, refused with the paste undone
            (
                "GoX id:a<CR><Esc>:tag 3 dep:a<CR>:del 5<CR>Gpuuuu\nu\n\
                 <C-r><C-r><C-r><C-r>Gkyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b\nH id:h\nJ id:j\nD\n", None),
                        ("\nB id:b dep:h\nH id:h\nJ id:j\nD\n\n", None),
                    ],
                    "\nB id:b dep:h\nH id:h\nJ dep:a id:j\nD\n\nA id:a dep:b\n",
                    "moved 1 task; relinked 3; 2 → 5 → 1 → 2 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    // its line changed since its cut, or since an earlier paste
    (
        "A id:a dep:b\nB id:b\nC id:c dep:a\nD id:d\nE id:e\nF id:f\n",
        "ggdd",
        &[
            (
                "Gpu\n<C-r>\n:tag 2 dep:e<CR>Gpyyu:tag 2 dep:f<CR>Gpyyu",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nC id:c\nD id:d\nE id:e\nF id:f\n",
                            None,
                        ),
                        ("\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\n", None),
                        (
                            "\nB id:b dep:c\nC dep:e dep:f id:c\nD id:d\n\
                             E id:e\nF id:f\n",
                            None,
                        ),
                    ],
                    "\nB id:b dep:c\nC dep:e dep:f id:c\nD id:d\nE id:e\n\
                     F id:f\nA id:a dep:b\n",
                    "moved 1 task; 2 → 6 → 1 → 2 would be a dependency cycle; \
                     dep:a not restored",
                ),
            ),
            // the loop is through one of another cut, which is not loose
            (
                "Gpu\n<C-r>\nGoX id:a<CR><Esc>:tag 3 dep:a<CR>:del 6<CR>\
                 :tag 2,3 dep:e<CR>ggPyyu",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nC id:c\nD id:d\nE id:e\nF id:f\n",
                            None,
                        ),
                        ("\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\n", None),
                        (
                            "\nB id:b dep:d\nC dep:e id:c\nD dep:e id:d\n\
                             E id:e\nF id:f\n\n",
                            None,
                        ),
                    ],
                    "\nB id:b dep:d\nC dep:e id:c\nD dep:e id:d\nE id:e\n\
                     F id:f\n\n",
                    "3 → A → 1 → 3 would be a dependency cycle — \
                     use :undep 1 on 3 first",
                ),
            ),
            // the last cut is refused its undo after the paste of both
            (
                "GoX id:a dep:b<CR><Esc>:tag 3 dep:a<CR>:del 6<CR>Gpu\nu\n\
                 <C-r>yyu\n",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:d\nC id:c\nD id:d\nE id:e\nF id:f\n\n",
                            None,
                        ),
                        ("\nB id:b\nC id:c\nD id:d\nE id:e\nF id:f\n\n", None),
                        (
                            "\nB id:b dep:d\nC id:c\nD id:d\nE id:e\nF id:f\n\n",
                            None,
                        ),
                    ],
                    "\nB id:b dep:d\nC id:c dep:a\nD id:d\nE id:e\nF id:f\n\
                     \nA id:a dep:b\n",
                    "moved 1 task; relinked 2; 3 → 6 → 1 → 3 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    // two with one text and id, each with its own mark
    (
        "A id:a dep:b\nB id:b\nC id:c dep:a\nD id:d\nC id:c dep:a\n",
        "ggdd",
        &[
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 2 dep:a<CR>:del 5<CR>\
                 Gpyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n\n", None),
                    ],
                    "\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n\n",
                    "2 → A → 1 → 2 would be a dependency cycle — \
                 :id 2 gives one a new id",
                ),
            ),
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4 dep:a<CR>:del 5<CR>\
                 ggPyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n\n", None),
                    ],
                    "\nB id:b dep:c\nC id:c\nD id:d\nC dep:a id:c\n\n\
                     A id:a dep:b\n",
                    "moved 1 task; relinked 4; 2 → 5 → 1 → 2 would be a \
                     dependency cycle; dep:a not restored; \
                     id:c is on 2 lines of todo.txt",
                ),
            ),
            // the one cut first is moved below the other
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4 dep:a<CR>ggjJJ\
                 :del 5<CR>Gpyyu",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\n", None),
                    ],
                    "\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\n",
                    "3 → A → 1 → 3 would be a dependency cycle — \
                     :id 3 gives one a new id",
                ),
            ),
            // the first of them is gone, and the other is on the loop
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 2 dep:a<CR>:del 5<CR>\
                 Gpyyu:del 2<CR>",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b dep:c\n\nD id:d\nC id:c\n\n", None),
                    ],
                    "\nB id:b dep:c\n\nD id:d\nC id:c\n\nA id:a dep:b\n",
                    "moved 1 task; a dependent of a changed since; \
                     3 → 4 → 1 → 3 would be a dependency cycle; \
                     dep:a not restored",
                ),
            ),
            // the first of them has another id
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4 dep:a<CR>:del 5<CR>\
                 Gpyyu:id 2 zz<CR>",
                "Gp",
                (
                    &[
                        ("\nB id:b dep:c\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b\nC id:c\nD id:d\nC id:c\n", None),
                        ("\nB id:b dep:c\nC id:zz\nD id:d\nC id:c\n\n", None),
                    ],
                    "\nB id:b dep:c\nC id:zz\nD id:d\nC id:c\n\n",
                    "4 → A → 1 → 4 would be a dependency cycle — \
                     use :undep 1 on 4 first",
                ),
            ),
        ],
    ),
    // the paste that has the two marks gave the line a new id
    (
        "A id:a dep:b\nB id:b\nD id:d dep:a\nC id:c dep:a\nE id:e\n",
        "ggdd",
        &[(
            "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 2,4 dep:a<CR>gg1jJ\
             :del 5<CR>\nGpyyu",
            "Gp",
            (
                &[
                    ("\nB id:b dep:c\nD id:d\nC id:c\nE id:e\n", None),
                    ("\nB id:b\nD id:d\nC id:c\nE id:e\n", None),
                    ("\nB id:b\nC id:c\nD id:d\nE id:e\n\nZ id:a\n", None),
                    ("\nB id:b dep:c\nC id:c\nD id:d\nE id:e\n\n", None),
                ],
                "\nB id:b dep:c\nC id:c\nD dep:t001 id:d\nE dep:t001 id:e\n\n\
                 2026-09-29 A dep:b id:t001\n",
                "moved 1 task; relinked 3, 4; 2 → 5 → 1 → 2 would be a \
                 dependency cycle; dep:t001 not restored",
            ),
        )],
    ),
    // the twins wait for two lines cut, and a paste gave the first one link
    (
        "A id:a dep:b\nX id:x\nB id:b\nC id:c dep:a dep:x\nD id:d\n\
         C id:c dep:a dep:x\nE id:e\nF id:f\n",
        "ggVjd",
        &[(
            "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4,5,6 dep:a<CR>:del 7<CR>\
                 GpVjyu",
            "GpVjyu:del 2<CR>Gp",
            (
                &[
                    (
                        "\n\nB id:b dep:c\nC id:c\nD id:d\n\
                             C id:c\nE id:e\nF id:f\n",
                        None,
                    ),
                    (
                        "\n\nB id:b\nC id:c\nD id:d\nC id:c\n\
                             E id:e\nF id:f\n",
                        None,
                    ),
                    (
                        "\n\nB id:b dep:c\nC id:c\nD id:d\n\
                             C id:c\nE id:e\nF id:f\n\n",
                        None,
                    ),
                ],
                "\n\nB id:b dep:c\n\nD id:d\nC id:c\n\
                             E id:e\nF id:f\n\n",
                "3 → A → 1 → 3 would be a dependency cycle — \
                     use :undep 1 on 3 first",
            ),
        )],
    ),
    // two that are loose, where the first is moved below the second
    (
        "A id:a dep:b\nB id:b\nC id:c dep:a\nD id:d dep:a\nE id:e\n\
         F id:f\nG id:g\n",
        "ggdd",
        &[(
            "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4,5,6 dep:a<CR>ggjJ\
                 :del 7<CR>Gpyyu",
            "Gp",
            (
                &[
                    (
                        "\nB id:b dep:c\nC id:c\nD id:d\n\
                             E id:e\nF id:f\nG id:g\n",
                        None,
                    ),
                    (
                        "\nB id:b\nC id:c\nD id:d\nE id:e\n\
                             F id:f\nG id:g\n",
                        None,
                    ),
                    (
                        "\nB id:b dep:d\nD id:d\nC id:c\n\
                             E id:e\nF id:f\nG id:g\n\n",
                        None,
                    ),
                ],
                "\nB id:b dep:d\nD id:d\nC id:c dep:a\nE dep:a id:e\n\
                     F dep:a id:f\nG dep:a id:g\n\nA id:a dep:b\n",
                "moved 1 task; relinked 3, 4, 5, 6; 2 → 7 → 1 → 2 would \
                     be a dependency cycle; dep:a not restored",
            ),
        )],
    ),
    // the same after an outside edit: loose only if all with one text are
    (
        "A id:a dep:b\nB id:b\nD id:d\nC id:c dep:a\nC id:c dep:a\nE id:e\n\
         F id:f\n",
        "ggdd",
        &[
            // every one of them is loose, with the lines one lower at the undo
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 2,5,6 dep:a<CR>:del 7<CR>\
                 Gpyy\nu\n",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n",
                            None,
                        ),
                        (
                            "\nB id:b\nD id:d\nC id:c\nC id:c\nE id:e\n\
                             F id:f\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b\nD dep:a id:d\nC id:c dep:a\n\
                             C id:c dep:a\nE dep:a id:e\nF dep:a id:f\n\n\
                             A id:a dep:b\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n\n",
                            None,
                        ),
                    ],
                    "W\n\nB id:b dep:c\nD dep:a id:d\nC id:c\nC id:c dep:a\n\
                     E dep:a id:e\nF dep:a id:f\n\nA id:a dep:b\n",
                    "moved 1 task; relinked 3, 5, 6, 7; 4 → 8 → 2 → 4 would \
                     be a dependency cycle; dep:a not restored; id:c is on \
                     2 lines of todo.txt",
                ),
            ),
            // a paste left the first off for a loop, and then it is gone
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4,5,6 dep:a<CR>:del 7<CR>\
                 Gpyyu",
                "Gpyyu:del 3<CR>Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nD id:d\nC id:c\n\
                             C id:c\nE id:e\nF id:f\n",
                            None,
                        ),
                        (
                            "\nB id:b\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n",
                            None,
                        ),
                        (
                            "\nB id:b dep:c\nD id:d\nC id:c\n\
                             C id:c\nE id:e\nF id:f\n\n",
                            None,
                        ),
                    ],
                    "\nB id:b dep:c\nD id:d\n\nC id:c\n\
                             E id:e\nF id:f\n\n",
                    "3 → A → 1 → 3 would be a dependency cycle — \
                     use :undep 1 on 3 first",
                ),
            ),
            // two cuts, and one of the twins is loose: which, no line tells
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 3 dep:a<CR>:del 7<CR>\
                 GoZ id:a<CR><Esc>:tag 2,5,6 dep:a<CR>:del 7<CR>Gpyy\nu\n",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n",
                            None,
                        ),
                        (
                            "\nB id:b\nD id:d\nC id:c\nC id:c\nE id:e\n\
                             F id:f\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b\nD dep:a id:d\nC dep:a id:c\n\
                             C id:c dep:a\nE dep:a id:e\nF dep:a id:f\n\n\n\
                             A id:a dep:b\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n\n\n",
                            None,
                        ),
                    ],
                    "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\nE id:e\n\
                     F id:f\n\n\n",
                    "4 → A → 2 → 4 would be a dependency cycle — :id 4 \
                     gives one a new id",
                ),
            ),
            // the same, the other way round
            (
                "Gpu\n<C-r>\nGoZ id:a<CR><Esc>:tag 4 dep:a<CR>:del 7<CR>\
                 GoZ id:a<CR><Esc>:tag 2,5,6 dep:a<CR>:del 7<CR>Gpyy\nu\n",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n",
                            None,
                        ),
                        (
                            "\nB id:b\nD id:d\nC id:c\nC id:c\nE id:e\n\
                             F id:f\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b\nD dep:a id:d\nC id:c dep:a\n\
                             C dep:a id:c\nE dep:a id:e\nF dep:a id:f\n\n\n\
                             A id:a dep:b\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n\n\n",
                            None,
                        ),
                    ],
                    "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\nE id:e\n\
                     F id:f\n\n\n",
                    "4 → A → 2 → 4 would be a dependency cycle — :id 4 \
                     gives one a new id",
                ),
            ),
            // the cut of one of them was refused, after the paste took both
            (
                "GoZ id:a<CR><Esc>:tag 4,5,6 dep:a<CR>:del 7<CR>\
                 Gpuuuu\nu\n<C-r><C-r><C-r><C-r>Gkyy\nu\n",
                "Gp",
                (
                    &[
                        (
                            "\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n",
                            None,
                        ),
                        (
                            "\nB id:b\nD id:d\nC id:c\nC id:c\nE id:e\n\
                             F id:f\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b\nD id:d\nC id:c dep:a\n\
                             C dep:a id:c\nE dep:a id:e\nF dep:a id:f\n\n\
                             A id:a dep:b\n",
                            None,
                        ),
                        (
                            "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\n\
                             E id:e\nF id:f\n\n",
                            None,
                        ),
                    ],
                    "W\n\nB id:b dep:c\nD id:d\nC id:c\nC id:c\nE id:e\n\
                     F id:f\n\n",
                    "4 → A → 2 → 4 would be a dependency cycle — :id 4 \
                     gives one a new id",
                ),
            ),
        ],
    ),
    // told by the first of two cuts, as the undo of the last stands
    (
        "A id:a dep:z\nZ id:z\nX id:x dep:a\nP dep:a\n",
        "ggdd",
        &[(
            "Gpdduu",
            "uGp",
            (
                &[("\nZ id:z dep:x\nX id:x\nP\n", None)],
                "\nZ id:z dep:x\nX id:x\nP dep:a\nA id:a dep:z\n",
                "moved 1 task; relinked 3; 2 → 4 → 1 → 2 would be a \
                 dependency cycle; dep:a not restored",
            ),
        )],
    ),
    // the redo of a cut whose undo a loop refuses
    (
        "A id:a dep:b\nB id:b dep:a\nC dep:a\nD\n",
        "",
        &[
            (
                "",
                ":replace 1 N<CR>ggyy:del 1<CR>uu<C-r>Gp",
                (
                    &[],
                    "\nB id:b\nC\nD\n",
                    "1 → A → 1 would be a dependency cycle",
                ),
            ),
            (
                "ggVjy:append 3 w<CR>",
                "u:del 1<CR>uGp",
                (
                    &[("A id:a dep:b\nB id:b dep:a\nC dep:a w q\nD\n", None)],
                    "\nB id:b\nC dep:a w q\nD\nC dep:a\nA id:a dep:b\n",
                    "moved 2 tasks; relinked 2; 1 → 5 → 1 would be a \
                     dependency cycle; dep:a not restored",
                ),
            ),
        ],
    ),
    // the redo cuts a yanked line and one still to be pasted
    (
        "A0 id:a\nB id:b\nH dep:a\nI dep:b\nD\n",
        ":replace 1,2 New<CR>ggyy",
        &[
            (
                ":del 1,2<CR>u\nu\n",
                "<C-r>Gp",
                (
                    &[
                        ("New id:a q\nNew id:b\nH dep:a\nI dep:b\nD\n", None),
                        ("New id:a\nNew id:b\nH dep:a\nI dep:b\nD\n", None),
                    ],
                    "\n\nH dep:a\nI dep:b\nD\nA0 id:a\nB id:b\n",
                    "moved 2 tasks; relinked 1, 2",
                ),
            ),
            // made twice, each dependent is one still
            (
                ":del 1,2<CR>u\nu\n<C-r>u<C-r>",
                "Gp",
                (
                    &[
                        ("New id:a q\nNew id:b\nH dep:a\nI dep:b\nD\n", None),
                        ("New id:a\nNew id:b\nH dep:a\nI dep:b\nD\n", None),
                        ("\n\nH q\nI\nD\n", None),
                    ],
                    "\n\nH q\nI dep:b\nD\nA0 id:a\nB id:b\n",
                    "moved 2 tasks; relinked 2; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
        ],
    ),
    // cut again while the text of an earlier step is owed
    (
        THREE,
        "ggyy",
        &[
            (
                ":append 1 w<CR>:del 1<CR>u\nu\n",
                "<C-r>Gp",
                (
                    &[
                        ("Aq w id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n", None),
                        WORDED,
                    ],
                    THREE_MOVED,
                    "moved 1 task; relinked 1, 2, 3",
                ),
            ),
            (
                ":append 1 w<CR>:del 1<CR>u\nu\n",
                "<C-r>u:del 1<CR>Gp",
                (
                    &[
                        ("Aq w id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n", None),
                        WORDED,
                    ],
                    THREE_MOVED,
                    "moved 1 task; relinked 1, 2, 3",
                ),
            ),
        ],
    ),
    // each dependent is one still, also when its line was out at a paste, and
    // pasted as the first cut left it
    (
        "2026-09-29 A id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n",
        "ggyy",
        &[
            (
                ":del 1<CR>GoA id:a<CR><Esc>:tag 1 dep:a<CR>\
                 :append 1 z<CR>:append 5 w<CR>",
                "u:del 5<CR>:del 1<CR>Gpuu:replace 1 H<CR>Gp",
                (
                    &[("\nH dep:a z\nI\nJ\nD\n2026-09-29 A w q id:a\n", None)],
                    "\nH dep:a\nI dep:a\nJ dep:a\nD\n\n2026-09-29 A id:a\n",
                    "moved 1 task; relinked 1, 2, 3",
                ),
            ),
            // cut a third time too
            (
                ":del 1<CR>GoA id:a<CR><Esc>:tag 1 dep:a<CR>\
                 :append 1 z<CR>:append 5 w<CR>",
                "u:del 5<CR>GoA id:a<CR><Esc>:tag 1 dep:a<CR>\
                 :append 1 y<CR>:del 5<CR>:del 1<CR>Gpuu:replace 1 H<CR>Gp",
                (
                    &[("\nH dep:a z\nI\nJ\nD\n2026-09-29 A w q id:a\n", None)],
                    "\nH dep:a\nI dep:a\nJ dep:a\nD\n\n\n\
                     2026-09-29 A id:a\n",
                    "moved 1 task; relinked 1, 2, 3",
                ),
            ),
            // given its link back by another program
            (
                ":del 1<CR>GoA id:a<CR><Esc>:tag 1 dep:a<CR>\
                 :append 5 w<CR>\nu:del 5<CR>",
                "uuGp",
                (
                    &[
                        ("\nH dep:a\nI\nJ\nD\n2026-09-29 A w q id:a\n", None),
                        ("\nH dep:a\nI\nJ\nD\n\n", None),
                    ],
                    "\nH dep:a\nI dep:a\nJ dep:a\nD\n\n2026-09-29 A id:a\n\
                     2026-09-29 A w q id:t001\n",
                    "pasted 2 tasks (1 task moved); relinked 1, 2, 3",
                ),
            ),
        ],
    ),
    // a link to a copy the first cut's links went to, taken off since the
    // second cut, is the person's
    (
        "2026-09-29 A id:a\nH dep:a\nI dep:a\nD\n",
        "ggdd",
        &[(
            "GoA id:a<CR><Esc>Gp:untag 1,2 dep:t001<CR>\
             :tag 1,2 dep:a<CR>:append 4 w<CR>",
            "u:del 4<CR>:tag 1 dep:t001<CR>:untag 1 dep:t001<CR>Gp",
            (
                &[(
                    "\nH dep:a\nI dep:a\nD\n2026-09-29 A w q id:a\n\
                     2026-09-29 A id:t001\n",
                    None,
                )],
                "\nH\nI dep:a\nD\n\n2026-09-29 A id:t001\n\
                 2026-09-29 A id:a\n",
                "moved 1 task; relinked 2",
            ),
        )],
    ),
    // but not where the first cut's line leaves the yank for the lost one
    (
        "A id:a\nH dep:a\nI dep:a\nD\n",
        "ggdd",
        &[(
            "GoA id:a<CR><Esc>Gp:untag 1,2 dep:t001<CR>\
             :tag 1,2 dep:a<CR>:append 4 w<CR>",
            "u:del 4<CR>:tag 1 dep:t001<CR>:untag 1 dep:t001<CR>Gp",
            (
                &[(
                    "\nH dep:a\nI dep:a\nD\n2026-09-29 A w q id:a\n\
                     2026-09-29 A id:t001\n",
                    None,
                )],
                "\nH dep:a\nI dep:a\nD\n\n2026-09-29 A id:t001\n\
                 2026-09-29 A id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // and once more, when the text of another is
    (
        "X id:a\nH dep:a\nI dep:a\nD\n",
        "",
        &[(
            ":replace 1 A<CR>:replace 1 V<CR>:del 1<CR>u\nu\n<C-r>u\nu\n",
            "<C-r>Gp",
            (
                &[
                    ("V id:a q\nH dep:a\nI dep:a\nD\n", None),
                    ("V id:a\nH dep:a\nI dep:a\nD\n", None),
                    ("V id:a q\nH dep:a\nI dep:a\nD\nA id:a\n", None),
                    ("V id:a\nH dep:a\nI dep:a\nD\n", None),
                ],
                "\nH dep:a\nI dep:a\nD\nX id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // cut by two steps, one of them refused
    (
        "A id:a\nB id:b\nH dep:a\nI dep:b\nJ dep:a dep:b\nE\n",
        "ggVGy",
        &[(
            ":append 6 v<CR>:del 1<CR>u:append 6 x<CR>\nu:del 1,2<CR>\n",
            "uGp",
            (
                &[
                    (
                        "A id:a\nB id:b\nH dep:a\nI dep:b\nJ dep:a dep:b\n\
                         E v x q\n",
                        None,
                    ),
                    ("\n\nH\nI\nJ q\nE v x q\n", None),
                ],
                "\n\nH dep:a\nI dep:b\nJ q\nE v x q\nE v\nA id:a\nB id:b\n",
                "moved 3 tasks; relinked 1, 2; a dependent of a changed \
                 since; dep:a not restored; a dependent of b changed since; \
                 dep:b not restored",
            ),
        )],
    ),
    // one put back before the cut is refused is as the refused undo finds it
    (
        THREE,
        "ggyy",
        &[
            (
                ":append 5 w<CR>\nu:replace 1 V<CR>:del 1<CR>\n\n",
                "uGp",
                (
                    &[
                        ("A id:a\nH dep:a\nI dep:a\nJ dep:a\nD w q\n", None),
                        ("\nH q\nI\nJ\nD w q\n", None),
                        ("\nH\nI\nJ\nD w q\n", None),
                        ("\nH\nI q\nJ\nD w q\n", None),
                    ],
                    "\nH dep:a\nI q\nJ dep:a\nD w q\nD\nV id:a\n",
                    "moved 2 tasks; relinked 1, 3; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                ":replace 1 V<CR>:del 1<CR>\n\n\
                 GoX id:a<CR><Esc>:tag 2 dep:a<CR>\n",
                "uuuGp",
                (
                    &[
                        ("\nH q\nI\nJ\nD\n", None),
                        ("\nH\nI\nJ\nD\n", None),
                        ("\nH\nI\nJ\nD\n2026-09-29 X id:a\n", None),
                        ("\nH\nI\nJ q\nD\n2026-09-29 X id:a\n", None),
                    ],
                    "\nH dep:a\nI\nJ q\nD\nV id:a\n",
                    "moved 1 task; relinked 1; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
        ],
    ),
    // a cut whose lines the yank let go of for others that were lost
    (
        THREE,
        ":append 5 w<CR>ggdd",
        &[(
            "\nuu<C-r>",
            "uGp",
            (
                &[
                    ("\nH\nI\nJ\nD w q\n", None),
                    ("\nH q\nI\nJ\nD w q\n", None),
                ],
                "\nH q\nI dep:a\nJ dep:a\nD w q\nD\nA id:a\n",
                "moved 2 tasks; relinked 2, 3; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // a cut whose links went with its paste, refused for a loop
    (
        "A id:a dep:d\nH id:h dep:a\nI dep:a\nJ dep:a\nD id:d\nE id:e dep:h\n",
        "dd",
        &[(
            "Gpu\n<C-r>\n",
            "uGp",
            (
                &[
                    ("\nH id:h\nI\nJ\nD id:d dep:e\nE id:e dep:h\n", None),
                    ("\nH id:h\nI\nJ\nD id:d\nE id:e dep:h\n", None),
                    ("\nH id:h\nI q\nJ\nD id:d\nE id:e dep:h\n", None),
                ],
                "\nH id:h dep:a\nI q\nJ dep:a\nD id:d\nE id:e dep:h\n\
                 A id:a dep:d\n",
                "moved 1 task; relinked 1, 3; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // a cut dropped while the yank owes an earlier step its line
    (
        THREE,
        ":append 5 w<CR>ggdd:append 4 z<CR>",
        &[(
            "",
            "uu:append 1 y<CR>Gp",
            (
                &[("\nH\nI\nJ q\nD w z q\n", None)],
                "\nH y\nI dep:a\nJ q\nD w z q\nD w\nA id:a\n",
                "moved 2 tasks; relinked 2; a dependent of a changed since; \
                 1 changed since; dep:a not restored",
            ),
        )],
    ),
    // a cut of two lines with one id, one put back: the other is pasted
    (
        "A id:a\nB id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n",
        "gg2dd",
        &[(
            "",
            "u:tag 3 dep:a<CR>\nGp",
            (
                &[("\n\nH\nI\nJ q\nD\nA id:a\n", None)],
                "\n\nH dep:t001\nI dep:t001\nJ q dep:a\nD\nA id:a\n\
                 2026-09-29 B id:t001\n",
                "pasted 1 task; relinked 1, 2; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // a line that two cuts took a link of each is where the later left it
    (
        "A id:a\nB id:b\nC dep:a dep:b\nD dep:a\nE dep:b\n",
        "dd",
        &[
            (
                "ggdd",
                "uuGp",
                (
                    &[("\n\nC\nD q\nE q\n", None)],
                    "\n\nC dep:a dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1; a dependent of b changed \
                     since; dep:b not restored; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                "ggdd",
                "uuGp",
                (
                    &[("\n\nC\nD\nE q\n", None)],
                    "\n\nC dep:a dep:b\nD dep:a\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1, 2; a dependent of b changed \
                     since; dep:b not restored",
                ),
            ),
            (
                "ggdd",
                "uGp",
                (
                    &[("\n\nC\nD q\nE q\n", None)],
                    "\n\nC dep:b\nD q\nE q\nB id:b\n",
                    "moved 1 task; relinked 1; a dependent of b changed \
                     since; dep:b not restored",
                ),
            ),
            // not once a write or a reading came between the two refused
            (
                "ggdd",
                "u:append 1 z<CR>uuGp",
                (
                    &[("\n\nC\nD q\nE q\n", None)],
                    "\n\nC dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1; a dependent of b changed \
                     since; dep:b not restored; 2 dependents of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                "ggdd\nu",
                "uGp",
                (
                    &[("\n\nC\nD q\nE q\n", None), ("\n\nC\nD\nE q\n", None)],
                    "\n\nC dep:b\nD dep:a\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1, 2; a dependent of b changed \
                     since; dep:b not restored; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            // not where an own edit wrote other words on it
            (
                ":append 2 w<CR>:del 1<CR>",
                "uuuGp",
                (
                    &[("\n\nC w\nD q\nE q\n", None)],
                    "\n\nC dep:b w\nD q\nE q\nB id:b\nC dep:b\nA id:a\n",
                    "moved 3 tasks; relinked 1; a dependent of b changed \
                     since; dep:b not restored; 2 dependents of a changed \
                     since; dep:a not restored",
                ),
            ),
            // and where another program had moved it between the two cuts
            (
                "\n:del 2<CR>",
                "uuGp",
                (
                    &[
                        ("New\n\nB id:b\nC dep:b\nD\nE dep:b\n", None),
                        ("New\n\n\nC\nD q\nE q\n", None),
                    ],
                    "New\n\n\nC dep:a dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 2; a dependent of b changed \
                     since; dep:b not restored; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            // where that added one that reads the same, neither is it
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("\nB id:b\nC dep:b\nC dep:b\nD\nE dep:b\n", None),
                        ("\n\nC\nC\nD q\nE q\n", None),
                    ],
                    "\n\nC dep:b\nC dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1, 2; a dependent of b changed \
                     since; dep:b not restored; 2 dependents of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("\nB id:b\nC dep:b\nC dep:b\nD\nE dep:b\n", None),
                        ("\n\nC\nC w\nD q\nE q\n", None),
                    ],
                    "\n\nC\nC w\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; 3 dependents of b changed since; dep:b \
                     not restored; 2 dependents of a changed since; dep:a \
                     not restored",
                ),
            ),
            // nor the one left where the later cut took the other out
            (
                "\n:del 1,3<CR>",
                "uuGp",
                (
                    &[
                        ("\nB id:b\nC dep:b\nC dep:b\nD\nE dep:b\n", None),
                        ("\n\nC\n\nD q\nE q\n", None),
                    ],
                    "\n\nC dep:b\n\nD q\nE q\nB id:b\nC dep:b\nA id:a\n",
                    "moved 3 tasks; relinked 1; a dependent of b changed \
                     since; dep:b not restored; 2 dependents of a changed \
                     since; dep:a not restored",
                ),
            ),
        ],
    ),
    // another that reads as it did is not it, which waits for one only
    (
        "A id:a\nB id:b\nC dep:a dep:b\nC dep:b\nD dep:a\nE dep:b\n",
        "dd",
        &[
            (
                "ggdd",
                "uuGp",
                (
                    &[("\n\nC\nC\nD q\nE q\n", None)],
                    "\n\nC dep:a dep:b\nC dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1, 2; a dependent of b changed \
                     since; dep:b not restored; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("\nB id:b\nC dep:b w\nC dep:b\nD q\nE dep:b\n", None),
                        ("\n\nC w\nC\nD q\nE q\n", None),
                    ],
                    "\n\nC dep:b w\nC dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1, 2; a dependent of b changed \
                     since; dep:b not restored; 2 dependents of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("\nB id:b\nC dep:b\nD q\nE dep:b\n", None),
                        ("\n\nC\nD q\nE q\n", None),
                    ],
                    "\n\nC dep:b\nD q\nE q\nB id:b\nA id:a\n",
                    "moved 2 tasks; relinked 1; a dependent of b changed \
                     since; dep:b not restored; 2 dependents of a changed \
                     since; dep:a not restored",
                ),
            ),
        ],
    ),
    // nor one that waited for the same task, or that another cut left so
    (
        "A id:a\nB id:b\nT dep:b dep:a\nT dep:b\nS dep:a dep:b\n",
        ":del 2<CR>",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a\n\nT dep:a\nT w\nS dep:a\n", None),
                    ("\n\nT\nT w\nS q\n", None),
                ],
                "\n\nT dep:b dep:a\nT w\nS q\nA id:a\nB id:b\n",
                "moved 2 tasks; relinked 1; a dependent of a changed since; \
                 dep:a not restored; 2 dependents of b changed since; dep:b \
                 not restored",
            ),
        )],
    ),
    (
        "A id:a\nB id:b\nT dep:a\nT dep:b\nS dep:a dep:b\n",
        ":del 2<CR>",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a\n\nT dep:a\nT w\nS dep:a\n", None),
                    ("\n\nT\nT w\nS q\n", None),
                ],
                "\n\nT dep:a\nT w\nS q\nA id:a\nB id:b\n",
                "moved 2 tasks; relinked 1; a dependent of a changed since; \
                 dep:a not restored; 2 dependents of b changed since; dep:b \
                 not restored",
            ),
        )],
    ),
    (
        "A id:a\nB id:b\nF id:f\nT dep:a dep:b\nT dep:a dep:f\n\
         C dep:a dep:b dep:f\n",
        ":del 2<CR>",
        &[(
            ":del 1<CR>:del 1,2<CR>",
            "uuuGp",
            (
                &[("\n\n\n\nT\nC q\n", None)],
                "\n\n\n\nT dep:a dep:f\nC q\nF id:f\nT\nA id:a\nB id:b\n",
                "moved 4 tasks; relinked 1; a dependent of f changed since; \
                 dep:f not restored; 2 dependents of a changed since; dep:a \
                 not restored; 2 dependents of b changed since; dep:b not \
                 restored",
            ),
        )],
    ),
    // nor the line a later cut left so, also of one refused before a reading
    (
        "A id:a\nB id:b\nC dep:b\nC dep:a\nD dep:a\n",
        "dd",
        &[
            (
                "ggdd",
                "uuGp",
                (
                    &[("\n\nC\nC q\nD q\n", None)],
                    "\n\nC\nC q\nD q\nB id:b\nA id:a\n",
                    "moved 2 tasks; a dependent of b changed since; \
                     dep:b not restored; 2 dependents of a changed since; \
                     dep:a not restored",
                ),
            ),
            (
                "ggdd\nu",
                "uGp",
                (
                    &[("\n\nC q\nC\nD\n", None), ("\n\nC\nC q\nD q\n", None)],
                    "\n\nC\nC q\nD q\nB id:b\nA id:a\n",
                    "moved 2 tasks; a dependent of b changed since; \
                     dep:b not restored; 2 dependents of a changed since; \
                     dep:a not restored",
                ),
            ),
        ],
    ),
    // also of one refused whole, as a line it wrote names an older cut's id
    (
        "Z id:z\nA id:a\nB id:b\nC dep:b\nC dep:a\nD dep:a\nQ dep:z dep:b\n",
        "dd",
        &[(
            "Gpggddggdd\nu",
            "uGp",
            (
                &[
                    ("\n\n\nC q\nC\nD\nQ dep:z\nZ id:z\n", None),
                    ("\n\n\nC\nC q\nD q\nQ dep:z\nZ id:z\n", None),
                ],
                "\n\n\nC\nC q\nD q\nQ dep:z\nZ id:z\nB id:b\nA id:a\n",
                "moved 2 tasks; 2 dependents of b changed since; dep:b not \
                 restored; 2 dependents of a changed since; dep:a not restored",
            ),
        )],
    ),
    // nor one that read so when it was cut, where an own edit wrote over it
    (
        "A id:a\nB id:b\nF id:f\nC\nC dep:a\nS dep:a dep:b\n",
        "dd",
        &[(
            "ggVjd:append 2 t<CR>\n",
            "uuuGp",
            (
                &[("\n\n\nC\n\nS\n", None), ("\n\n\nC\nC\n\nS q\n", None)],
                "\n\n\nC\nC\n\nS q\nB id:b\nF id:f\nA id:a\n",
                "moved 3 tasks; a dependent of b changed since; dep:b not \
                 restored; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // nor its twin, where an own edit wrote over one that read so
    (
        "A id:a\nB id:b\nC dep:a\nC\nD dep:a\nE dep:b\n",
        "dd",
        &[(
            ":append 2 t<CR>\n:del 1<CR>",
            "uuuGp",
            (
                &[
                    ("\nB id:b\nC\nC\nD q\nE dep:b\n", None),
                    ("\n\nC\nC\nD q\nE q\n", None),
                ],
                "\n\nC\nC\nD q\nE q\nB id:b\nA id:a\n",
                "moved 2 tasks; a dependent of b changed since; dep:b not \
                 restored; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // nor another put where it was, which a later edit made read so
    (
        "A id:a\nB id:b\nC dep:a\nD dep:a\nE dep:b\n",
        "dd",
        &[(
            ":append 2 t<CR>\n:replace 2 C dep:b<CR>:del 1<CR>",
            "uuuuGp",
            (
                &[
                    ("\nB id:b\nC z\nD\nE dep:b\n", None),
                    ("\n\nC\nD q\nE q\n", None),
                ],
                "\n\nC dep:b\nD q\nE q\nB id:b\nC z\nA id:a\n",
                "moved 3 tasks; relinked 1; a dependent of b changed since; \
                 dep:b not restored; 2 dependents of a changed since; dep:a \
                 not restored",
            ),
        )],
    ),
    // nor one that reads so in another place, or where its twin had a link
    (
        "S dep:a\nD dep:a\nA id:a\nD\n",
        ":del 3<CR>",
        &[(
            "",
            "uGp",
            (
                &[("D\nD\n\nS w\n", None)],
                "D\nD\n\nS w\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    (
        "A id:a\nB id:b\nD dep:b\nE\nE dep:a\n",
        ":del 1<CR>",
        &[(
            "ggdd",
            "uuggP",
            (
                &[("New\n\n\nE\nE\nE q\nD dep:b\n", None)],
                "B id:b\nA id:a\nNew\n\n\nE\nE\nE q\nD dep:b\n",
                "moved 2 tasks; a dependent of b changed since; dep:b not \
                 restored; a dependent of a changed since; dep:a not restored",
            ),
        )],
    ),
    (
        "D\nD dep:a\nB id:b\nA id:a\nS dep:b dep:a\n",
        ":del 4<CR>",
        &[(
            "\n4Gdd",
            "uuGp",
            (
                &[
                    ("D\nD\nD\nB id:b\n\nS dep:b\n", None),
                    ("D\nD\nD dep:a\n\n\nS q\n", None),
                ],
                "D\nD\nD dep:a\n\n\nS q\nB id:b\nA id:a\n",
                "moved 2 tasks; a dependent of b changed since; dep:b not \
                 restored; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    (
        "A id:a\nB id:b\nF id:f\nC dep:f\nC dep:a\nD dep:a\nG dep:b\n",
        "dd",
        &[(
            ":del 2<CR>:del 3<CR>\nu",
            "uuGp",
            (
                &[
                    ("\n\n\nC q\nC\nD\nG\n", None),
                    ("\n\n\nC\nC q\nD q\nG q\n", None),
                ],
                "\n\n\nC\nC q\nD q\nG q\nF id:f\nA id:a\n",
                "moved 2 tasks; a dependent of f changed since; \
                 dep:f not restored; 2 dependents of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // also one of three, and one of two ids that one cut took
    (
        "A id:a\nB id:b\nF id:f\nC dep:a dep:b dep:f\nG dep:f\n",
        "dd",
        &[(
            "ggdd:del 1<CR>",
            "uuuGp",
            (
                &[("\n\n\nC\nG q\n", None)],
                "\n\n\nC dep:a dep:b dep:f\nG q\nF id:f\nB id:b\nA id:a\n",
                "moved 3 tasks; relinked 1; a dependent of f changed since; \
                 dep:f not restored",
            ),
        )],
    ),
    (
        "A id:a\nF id:f\nB id:b\nC dep:a dep:b dep:f\nE dep:b\n",
        "Vjd",
        &[(
            "ggdd",
            "uuGp",
            (
                &[("\n\n\nC\nE q\n", None)],
                "\n\n\nC dep:a dep:b dep:f\nE q\nB id:b\nA id:a\nF id:f\n",
                "moved 3 tasks; relinked 1; a dependent of b changed since; \
                 dep:b not restored",
            ),
        )],
    ),
    // the step undone last wrote last: another line has the words the first
    // left on the one that waited
    (
        "A id:a\nC dep:a\nC\nD dep:a\n",
        "dd",
        &[(
            ":replace 2 M<CR>Gpuuggyy",
            "<C-r><C-r>Gp",
            (
                &[("\nC q\nC\nM\nD it\n", None)],
                "\nC q\nC\nM\nD it\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // and so where no undo came between
    (
        "A id:a\nC dep:a\nM\nD dep:a\n",
        "dd",
        &[(
            ":replace 2 C<CR>ggyy",
            "uuGp",
            (
                &[("\nC q\nC\nM\nD it\n", None)],
                "\nC q\nC\nM\nD it\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // a later step, or another program, can leave the words the first cut left
    // on a line that is another: it is not told for the one that waited
    (
        "A id:a\nB id:b\nC dep:a\nD dep:b\nC\n(A) D\n(A) X\nE\n",
        ":del 2<CR>:del 1<CR>",
        &[(
            ":depri 4,5<CR>",
            "uuuGp",
            (
                &[("\nC\n\n\nC q\nD q\n\nD\nX q\nE\n", None)],
                "\nC\n\n\nC q\nD q\n\nD\nX q\nE\nA id:a\nB id:b\n",
                "moved 2 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of b changed since; dep:b not \
                 restored",
            ),
        )],
    ),
    (
        "A id:a\nB id:b\nC dep:a\nD dep:b\nC\n",
        ":del 2<CR>:del 1<CR>",
        &[(
            "",
            "uuGp",
            (
                &[("\n\nC\nD\nC q\nD q\nC q\n", None)],
                "\n\nC\nD\nC q\nD q\nC q\nA id:a\nB id:b\n",
                "moved 2 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of b changed since; dep:b not \
                 restored",
            ),
        )],
    ),
    // one that may be another at the second cut has no link of the first
    (
        "Old\nBeta dep:a dep:z\nAlpha id:a\nZed id:z\nQ dep:z\n",
        ":del 3<CR>",
        &[(
            "\n:del 3<CR>",
            "uuGp",
            (
                &[
                    ("Beta dep:z\nNew\n\nZed id:z\nQ dep:z\n", None),
                    ("Beta\nNew\n\n\nQ q\n", None),
                ],
                "Beta dep:z\nNew\n\n\nQ q\nZed id:z\nAlpha id:a\n",
                "moved 2 tasks; relinked 1; a dependent of z changed since; \
                 dep:z not restored; a dependent of a changed since; dep:a \
                 not restored",
            ),
        )],
    ),
    // a lost line moves in once, whatever reads the same in done.txt: the next
    // paste makes a copy
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\n",
        ":del 1,2<CR>",
        &[(
            "",
            "uGpGp",
            (
                &[("\n\nB q\n", None)],
                "\n\nB q\nx 2026-09-01 Old\nA id:a\n\
                 2026-09-29 Old id:t001\n2026-09-29 A id:t002\n",
                "pasted 2 tasks",
            ),
        )],
    ),
    // also where two steps lost one each
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\n\
         x 2026-09-01 Old\nC id:c\nD dep:c\n",
        ":set noauto_archive<CR>:del 1,2<CR>:del 2,3<CR>",
        &[(
            "",
            "uuGpGp",
            (
                &[("\n\nB q\n\n\nD q\n", None)],
                "\n\nB q\n\n\nD q\n\
                 x 2026-09-01 Old\nC id:c\nx 2026-09-01 Old\nA id:a\n\
                 2026-09-29 Old id:t001\n2026-09-29 C id:t002\n\
                 2026-09-29 Old id:t003\n2026-09-29 A id:t004\n",
                "pasted 4 tasks",
            ),
        )],
    ),
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\nC id:c\nD dep:c\n",
        ":del 4<CR>:del 1,2<CR>",
        &[(
            "",
            "uuGpGp",
            (
                &[("\n\nB q\n\nD q\n", None)],
                "\n\nB q\n\nD q\nx 2026-09-01 Old\nA id:a\nC id:c\n\
                 2026-09-29 Old id:t001\n2026-09-29 A id:t002\n\
                 2026-09-29 C id:t003\n",
                "pasted 3 tasks",
            ),
        )],
    ),
    // a task that has an id is not lost once it is back, in either file
    (
        "T id:t\nA id:a\nB dep:a\n",
        ":del 1,2<CR>",
        &[
            (
                "",
                "uGp",
                (
                    &[("\n\nB q\n", Some("T id:t\n"))],
                    "\n\nB q\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "",
                "uGp",
                (
                    &[("T id:t\n\nB q\n", None)],
                    "T id:t\n\nB q\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
        ],
    ),
    // nor where another line of it stands
    (
        "T id:t\nA id:a\nB dep:a\nT id:t\n",
        ":del 1,2<CR>",
        &[(
            "",
            "uGp",
            (
                &[("\n\nB q\nT id:t\n", None)],
                "\n\nB q\nT id:t\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    (
        "T id:t\nT id:t\nA id:a\nB dep:a\n",
        ":del 1,3<CR>",
        &[(
            "",
            "uGp",
            (
                &[("\nT id:t\n\nB q\n", None)],
                "\nT id:t\n\nB q\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // nor is another one that was cut, once one line of it is back
    (
        "T id:t\nT id:t\nA id:a\nB dep:a\n",
        ":del 1,2,3<CR>",
        &[(
            "",
            "uGp",
            (
                &[("T id:t\n\n\nB q\n", None)],
                "T id:t\n\n\nB q\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // at a later refused undo too; where none is back, two cuts lost one task
    (
        "T id:t\nT id:t\nA id:a\nB dep:a\nC id:c\nD dep:c\n",
        ":del 5<CR>:del 1,2,3<CR>",
        &[(
            "\nu",
            "uGp",
            (
                &[
                    ("\n\n\nB q\n\nD\n", None),
                    ("T id:t\n\n\nB q\n\nD q\n", None),
                ],
                "T id:t\n\n\nB q\n\nD q\nA id:a\nC id:c\n",
                "moved 2 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of c changed since; dep:c not \
                 restored",
            ),
        )],
    ),
    (
        "T id:t\nT id:t\nA id:a\nB dep:a\nC id:c\nD dep:c\n",
        ":del 1,5<CR>:del 1,2<CR>",
        &[(
            "",
            "uuGp",
            (
                &[("\n\n\nB q\n\nD q\n", None)],
                "\n\n\nB q\n\nD q\nT id:t\nA id:a\nC id:c\n",
                "moved 3 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of c changed since; dep:c not \
                 restored",
            ),
        )],
    ),
    // also where a write of ours puts in one more line of it between
    (
        "T id:t\nT id:t\nA id:a\nB dep:a\nC id:c\nD dep:c\n",
        ":del 1,5<CR>:del 1,2<CR>",
        &[(
            "\nu:restore done:1<CR>",
            "uuGp",
            (
                &[
                    ("\n\n\nB q\n\nD\n", Some("x 2026-09-01 T id:t\n")),
                    ("\n\n\nB q\n\nD q\n", Some("x 2026-09-01 T id:t\n")),
                ],
                "\n\n\nB q\n\nD q\n2026-09-29 T id:t001\nA id:a\nC id:c\n",
                "pasted 3 tasks (2 tasks moved); a dependent of a changed \
                 since; dep:a not restored; a dependent of c changed since; \
                 dep:c not restored",
            ),
        )],
    ),
    // one of the same id with other words is another line: it is still lost
    (
        "T id:t\nT two id:t\nA id:a\nB dep:a\n",
        ":del 1,2,3<CR>",
        &[(
            "",
            "uGp",
            (
                &[("\n\n\nB q\nT id:t\n", None)],
                "\n\n\nB q\nT id:t\n2026-09-29 T two id:t001\nA id:a\n",
                "pasted 2 tasks (1 task moved); a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // a line moves in once also where one that stood beside it went to
    // done.txt since
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\nx 2026-09-01 Old\n",
        ":del 1,2<CR>",
        &[(
            "",
            "u:archive<CR>GpGp",
            (
                &[("\n\nB q\nx 2026-09-01 Old\n", None)],
                "B q\nx 2026-09-01 Old\nA id:a\n\
                 2026-09-29 Old id:t001\n2026-09-29 A id:t002\n",
                "pasted 2 tasks",
            ),
        )],
    ),
    // or where a line of done.txt that reads the same is taken out since
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\nx 2026-09-01 Old\n",
        ":del 1,2<CR>",
        &[(
            "",
            "u:restore done:1<CR>GpGp",
            (
                &[("\n\nB q\nx 2026-09-01 Old\n", None)],
                "\n\nB q\nx 2026-09-01 Old\nOld\nx 2026-09-01 Old\nA id:a\n\
                 2026-09-29 Old id:t001\n2026-09-29 A id:t002\n",
                "pasted 2 tasks",
            ),
        )],
    ),
    // or where it was moved in and cut once before
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\n",
        "ggVjd",
        &[(
            "GpggjVjd",
            "uuuGpGp",
            (
                &[("\n\nB q\n\n\n", None)],
                "\n\nB q\n\n\nx 2026-09-01 Old\nA id:a\n\
                 2026-09-29 Old id:t001\n2026-09-29 A id:t002\n",
                "pasted 2 tasks",
            ),
        )],
    ),
    // one of two that were cut is back: the other is still lost
    (
        "x 2026-09-01 Old\nx 2026-09-01 Old\nA id:a\nB dep:a\nC id:c\n\
         D dep:c\n",
        ":del 5<CR>:del 1,2,3<CR>",
        &[(
            "",
            "uuGp",
            (
                &[("x 2026-09-01 Old\n\n\nB q\n\nD q\n", None)],
                "x 2026-09-01 Old\n\n\nB q\n\nD q\nx 2026-09-01 Old\n\
                 A id:a\nC id:c\n",
                "moved 3 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of c changed since; dep:c not \
                 restored",
            ),
        )],
    ),
    // one that is back in done.txt at the next refused undo is lost no more
    (
        "x 2026-09-01 Old\nA id:a\nB dep:a\nC id:c\nD dep:c\n",
        ":del 4<CR>:del 1,2<CR>",
        &[(
            "\nu",
            "uGp",
            (
                &[
                    ("\n\nB q\n\nD\n", None),
                    (
                        "\n\nB q\n\nD q\n",
                        Some("x 2026-09-01 Old\nx 2026-09-01 Old\n"),
                    ),
                ],
                "\n\nB q\n\nD q\nA id:a\nC id:c\n",
                "moved 2 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of c changed since; dep:c not \
                 restored",
            ),
        )],
    ),
    // of two that read alike the one of the file that misses it is lost
    (
        EMPTY_ONCE,
        "",
        &[
            (
                "\nGkVjd\nu:del 1,2<CR>\nu\n:del id:c<CR>",
                "uGp",
                (
                    &[
                        (EMPTY_ONCE, Some(EMPTY)),
                        (
                            "A id:a\nx 2026-09-01 pri:B\nB dep:a\nC id:c\n\
                             S dep:c\nR q\n",
                            None,
                        ),
                        ("\n\nB q\nC id:c\nS dep:c\nR q\n", None),
                        ("\n\nB q\nC id:c\nS dep:c\nR q\n", Some(EMPTY)),
                        ("\n\nB q\n\nS q\nR q\n", None),
                    ],
                    "\n\nB q\n\nS q\nR q\nZ id:z\nA id:a\n\
                     x 2026-09-01 pri:B\nC id:c\n",
                    "moved 4 tasks; a dependent of z changed since; dep:z \
                     not restored; a dependent of a changed since; dep:a not \
                     restored; a dependent of c changed since; dep:c not \
                     restored",
                ),
            ),
            (
                "\nGkVjd\nu:del 1,2<CR>\nu\n:del id:c<CR>",
                "uGp",
                (
                    &[
                        (EMPTY_ONCE, Some(EMPTY)),
                        (
                            "A id:a\nx 2026-09-01 pri:B\nB dep:a\nC id:c\n\
                             S dep:c\nR q\n",
                            None,
                        ),
                        ("\n\nB q\nC id:c\nS dep:c\nR q\n", None),
                        (
                            "\nx 2026-09-01 pri:B\nB q\nC id:c\nS dep:c\n\
                             R q\n",
                            None,
                        ),
                        ("\nx 2026-09-01 pri:B\nB q\n\nS q\nR q\n", None),
                    ],
                    "\nx 2026-09-01 pri:B\nB q\n\nS q\nR q\nZ id:z\n\
                     (B) 2026-09-29 id:t001\nA id:a\nC id:c\n",
                    "pasted 4 tasks (3 tasks moved); a dependent of z \
                     changed since; dep:z not restored; a dependent of a \
                     changed since; dep:a not restored; a dependent of c \
                     changed since; dep:c not restored",
                ),
            ),
        ],
    ),
    // also where one cut took one of each file, and another stands
    (
        EMPTY_TWICE,
        "",
        &[
            (
                "\njjVGdggyy",
                "uGp",
                (
                    &[
                        (EMPTY_TWICE, Some(EMPTY)),
                        ("R q\nx 2026-09-01 pri:B\n", Some(EMPTY)),
                    ],
                    "R q\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nZ id:z\n",
                    "moved 2 tasks; a dependent of z changed since; dep:z \
                     not restored",
                ),
            ),
            (
                "\njjVGkdggyy",
                "uGp",
                (
                    &[
                        (
                            EMPTY_TWICE,
                            Some("x 2026-09-01 pri:B\nx 2026-09-01 pri:B\n"),
                        ),
                        (
                            "R q\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n",
                            Some(EMPTY),
                        ),
                    ],
                    "R q\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\nZ id:z\n\
                     (B) 2026-09-29 id:t001\n",
                    "pasted 2 tasks (1 task moved); a dependent of z changed \
                     since; dep:z not restored",
                ),
            ),
            // both are back, in todo.txt
            (
                "\njjVGdggyy",
                "uGp",
                (
                    &[
                        (EMPTY_TWICE, Some(EMPTY)),
                        (
                            "R q\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n\
                             x 2026-09-01 pri:B\n",
                            Some(""),
                        ),
                    ],
                    "R q\nx 2026-09-01 pri:B\nx 2026-09-01 pri:B\n\
                     x 2026-09-01 pri:B\nZ id:z\n",
                    "moved 1 task; a dependent of z changed since; dep:z not \
                     restored",
                ),
            ),
        ],
    ),
    // two cuts took one each of todo.txt, where another stands in done.txt
    (
        "A id:a\nx 2026-09-01 pri:B\nB dep:a\nC id:c\nx 2026-09-01 pri:B\n\
         S dep:c\nx 2026-09-01 pri:B\n",
        "",
        &[(
            "\n:del 1,2<CR>\nu\n:del 2,3<CR>",
            "uGp",
            (
                &[
                    (
                        "A id:a\nx 2026-09-01 pri:B\nB dep:a\nC id:c\n\
                         x 2026-09-01 pri:B\nS dep:c\nx 2026-09-01 pri:B\n",
                        Some(EMPTY),
                    ),
                    (
                        "\n\nB q\nC id:c\nx 2026-09-01 pri:B\nS dep:c\n\
                         x 2026-09-01 pri:B\n",
                        None,
                    ),
                    (
                        "\n\nB q\nC id:c\nx 2026-09-01 pri:B\nS dep:c\n\
                         x 2026-09-01 pri:B\n",
                        None,
                    ),
                    ("\n\nB q\n\n\nS q\nx 2026-09-01 pri:B\n", None),
                ],
                "\n\nB q\n\n\nS q\nx 2026-09-01 pri:B\nA id:a\n\
                 x 2026-09-01 pri:B\nC id:c\nx 2026-09-01 pri:B\n",
                "moved 4 tasks; a dependent of a changed since; dep:a not \
                 restored; a dependent of c changed since; dep:c not restored",
            ),
        )],
    ),
    // one of todo.txt that was back before a later cut is not missed twice
    (
        "x 2026-09-01 pri:B\nC id:c\nA id:a\nx 2026-09-01 pri:B\nB dep:a\n\
         S dep:c\nR dep:z\nZ id:z\nx 2026-09-01 pri:B\n",
        "",
        &[(
            "\nGkkVjjd\nu\n:del 1,2<CR>\nu\n:del 2,3<CR>",
            "uGp",
            (
                &[
                    (
                        "x 2026-09-01 pri:B\nC id:c\nA id:a\n\
                         x 2026-09-01 pri:B\nB dep:a\nS dep:c\nR dep:z\n\
                         Z id:z\nx 2026-09-01 pri:B\n",
                        Some(EMPTY),
                    ),
                    (
                        "x 2026-09-01 pri:B\nC id:c\nA id:a\n\
                         x 2026-09-01 pri:B\nB dep:a\nS dep:c\nR q\n\n\n",
                        None,
                    ),
                    (
                        "x 2026-09-01 pri:B\nC id:c\nA id:a\n\
                         x 2026-09-01 pri:B\nB dep:a\nS dep:c\nR q\n\
                         x 2026-09-01 pri:B\n\n",
                        None,
                    ),
                    (
                        "\n\nA id:a\nx 2026-09-01 pri:B\nB dep:a\nS q\nR q\n\
                         x 2026-09-01 pri:B\n\n",
                        None,
                    ),
                    (
                        "x 2026-09-01 pri:B\n\nA id:a\nx 2026-09-01 pri:B\n\
                         B dep:a\nS q\nR q\nx 2026-09-01 pri:B\n\n",
                        None,
                    ),
                    (
                        "x 2026-09-01 pri:B\n\n\n\nB q\nS q\nR q\n\
                         x 2026-09-01 pri:B\n\n",
                        None,
                    ),
                ],
                "x 2026-09-01 pri:B\n\n\n\nB q\nS q\nR q\n\
                 x 2026-09-01 pri:B\nZ id:z\nx 2026-09-01 pri:B\n\
                 (B) 2026-09-29 id:t001\nC id:c\nA id:a\n\n",
                "pasted 5 tasks (4 tasks moved); a dependent of z changed \
                 since; dep:z not restored; a dependent of c changed since; \
                 dep:c not restored; a dependent of a changed since; dep:a \
                 not restored",
            ),
        )],
    ),
];

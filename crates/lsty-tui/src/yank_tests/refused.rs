//! The dependents of cuts whose undo is refused, and of those made while the
//! last yank owes the text of a refused step.

use super::{Counted, THREE};

const THREE_MOVED: &str = "\nH dep:a\nI dep:a\nJ dep:a\nD\nA id:a\n";
/// An edit that puts back what another changed.
const WORDED: (&str, Option<&str>) =
    ("A w id:a\nH dep:a\nI dep:a\nJ dep:a\nD\n", None);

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
        "A id:a\nH dep:a\nI dep:a\nJ dep:a\nD dep:x\nX id:x\nE dep:y\nY id:y\n",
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
                    "\nB id:b\nC w q\nD\nC dep:a\nA id:a dep:b\n",
                    "moved 2 tasks",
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
                    "\nH\nI dep:a\nJ dep:a\nD\n\n2026-09-29 A id:a\n\
                     2026-09-29 A w q id:t001\n",
                    "pasted 2 tasks (1 task moved); relinked 2, 3; a \
                     dependent of a changed since; dep:a not restored",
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
];

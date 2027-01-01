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
];

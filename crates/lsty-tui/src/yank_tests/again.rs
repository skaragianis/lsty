//! The dependents cut again once another program put them back: each is one
//! still, also when it was changed or moved there.

use super::Counted;

/// Rows as in [`super::COUNTED_EDITS`].
pub(super) const AGAIN_EDITS: &[Counted] = &[
    // the undos of the cuts refused
    (
        "A id:a\nZ dep:a\n",
        "dd",
        &[
            (
                "\nggdd",
                "uuGp",
                (
                    &[("A id:a\nZ dep:a\n", None), ("\nZ more\n", None)],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nggdd",
                "uuuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\n", None),
                        ("A id:a\nZ dep:a\n", None),
                        ("\nZ more\n", None),
                    ],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd",
                "uuGp",
                (
                    &[("A id:a\nZ dep:a\n", None), ("\n", None)],
                    "\nA id:a\n",
                    "moved 1 task; a dependent of a is gone",
                ),
            ),
            (
                "\nggdd",
                "uuGp",
                (
                    &[("A id:a\nZ w dep:a\n", None), ("\nZ more\n", None)],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\n\nggdd",
                "uuGp",
                (
                    &[
                        ("A id:a\nZ w dep:a\n", None),
                        ("A id:a\nZ v dep:a\n", None),
                        ("\nZ more\n", None),
                    ],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("A id:a\nQ\nZ dep:a dep:q\nR id:q\n", None),
                        ("\nQ\nZ more\nR id:q\n", None),
                    ],
                    "\nQ\nZ more\nR id:q\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
        ],
    ),
    // another key, or another program, between the undos
    (
        "A id:a\nZ dep:a\n",
        "dd",
        &[
            (
                "\nggdd",
                "ujyyuGp",
                (
                    &[("A id:a\nZ dep:a\n", None), ("\nZ more\n", None)],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nggdd",
                "ujyyuuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\n", None),
                        ("A id:a\nZ dep:a\n", None),
                        ("\nZ more\n", None),
                    ],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nggdd",
                "ujyyujyyuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\n", None),
                        ("A id:a\nZ dep:a\n", None),
                        ("\nZ more\n", None),
                    ],
                    "\nZ more\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nu",
                "uGp",
                (
                    &[
                        ("A id:a\nZ dep:a\n", None),
                        ("\nZ more\n", None),
                        ("\nZ yet\n", None),
                    ],
                    "\nZ yet\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
        ],
    ),
    (
        "A id:a\nZ dep:a\nD\n",
        "dd",
        &[(
            "\nggdd",
            "uGdduuGp",
            (
                &[("A id:a\nZ dep:a\nD\n", None), ("\nZ more\nD\n", None)],
                "\nZ more\nD\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // of two, the one that no edit changed since is given its link back,
    // unless a paste gave it that
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "dd",
        &[
            (
                "\nggdd",
                "ujyyuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY dep:a\n", None),
                        ("\nZ more\nY\n", None),
                    ],
                    "\nZ more\nY dep:a\nA id:a\n",
                    "moved 1 task; relinked 2; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
            (
                "\nggdd\nuGp",
                "ggjyyuuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY dep:a\n", None),
                        ("\nZ more\nY\n", None),
                        ("\nZ more\nY w\n", None),
                    ],
                    "\nZ more\nY w\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nuGp",
                "uuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY dep:a\n", None),
                        ("\nZ more\nY\n", None),
                        ("\nZ more\nY w\n", None),
                    ],
                    "\nZ more\nY w\nA id:a\n",
                    "moved 1 task",
                ),
            ),
        ],
    ),
    (
        "A id:a\nZ dep:a\nY dep:a\nQ\n",
        "dd",
        &[
            (
                "\nggdd\nuGp",
                "GyyuuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY dep:a\nQ\n", None),
                        ("\nZ more\nY\nQ\n", None),
                        ("\n\n\nQ\n", None),
                    ],
                    "\n\n\nQ\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nuGp",
                "GyyuuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY dep:a\nQ\n", None),
                        ("\nZ\nY more\nQ\n", None),
                        ("\n\n\nQ\n", None),
                    ],
                    "\n\n\nQ\nA id:a\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nuGp",
                "GyyuuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY dep:a\nQ\n", None),
                        ("\nY\nQ\n", None),
                        ("\n\nQ\n", None),
                    ],
                    "\n\nQ\nA id:a\n",
                    "moved 1 task; a dependent of a is gone",
                ),
            ),
        ],
    ),
    // the second cut's links gone with its yank, and a third cut of the id
    (
        "A id:a\nZ dep:a\n",
        "dd",
        &[(
            "\nggdd\nu\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a\nZ dep:a\n", None),
                    ("\nZ more\n", None),
                    ("A id:a\nZ more\nY dep:a\n", None),
                    ("\nZ more\nY w\n", None),
                ],
                "\nZ more\nY w\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // the undo of the last cut refused for a loop
    (
        "A id:a dep:b\nZ id:z dep:a\nB id:b\n",
        "dd",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a dep:b\nZ w id:z dep:a\nB id:b\n", None),
                    ("\nZ w id:z\nB id:b dep:z\n", None),
                ],
                "\nZ w id:z\nB id:b dep:z\nA id:a dep:b\n",
                "moved 1 task; 1 → 3 → 2 → 1 would be a dependency cycle; \
                 dep:a not restored",
            ),
        )],
    ),
    (
        "A id:a dep:b\nZ id:z dep:a\nB id:b\nY dep:a\n",
        "dd",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a dep:b\nZ w id:z dep:a\nB id:b\nY dep:a\n", None),
                    ("\nZ w id:z\nB id:b dep:z\nY\n", None),
                ],
                "\nZ w id:z\nB id:b dep:z\nY dep:a\nA id:a dep:b\n",
                "moved 1 task; relinked 3; 1 → 4 → 2 → 1 would be a \
                 dependency cycle; dep:a not restored",
            ),
        )],
    ),
    // the undo of the middle cut of three refused for a loop
    (
        "A id:a dep:b\nZ id:z dep:a\nB id:b\n",
        "dd",
        &[
            (
                "\nggdd\nggdd",
                "uuuGp",
                (
                    &[
                        ("A id:a dep:b\nZ w id:z dep:a\nB id:b\n", None),
                        ("A id:a dep:b\nZ id:z dep:a\nB id:b\n", None),
                        ("\nZ w id:z\nB id:b dep:z\n", None),
                    ],
                    "\nZ w id:z\nB id:b dep:z\nA id:a dep:b\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
            (
                "\nggdd\nggdd",
                "ujyyuuGp",
                (
                    &[
                        ("A id:a dep:b\nZ w id:z dep:a\nB id:b\n", None),
                        ("A id:a dep:b\nZ id:z dep:a\nB id:b\n", None),
                        ("\nZ w id:z\nB id:b dep:z\n", None),
                    ],
                    "\nZ w id:z\nB id:b dep:z\nA id:a dep:b\n",
                    "moved 1 task; a dependent of a changed since; dep:a not \
                     restored",
                ),
            ),
        ],
    ),
    // the same in a yank held through the cuts, the middle one's link put
    // back by a step undone since
    (
        "A id:a dep:b\nZ id:z dep:a\nB id:b\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 1<CR>GoN id:a<CR><Esc>:append 1 dep:a<CR>uu\n\
             :del 1<CR>",
            "uuuGp",
            (
                &[
                    ("A id:a dep:b\nZ w id:z dep:a\nB id:b\n", None),
                    ("A id:a dep:b\nZ id:z dep:a\nB id:b\n", None),
                    ("\nZ w id:z\nB id:b dep:z\n", None),
                ],
                "\nZ w id:z\nB id:b dep:z\nA id:a dep:b\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // the first cut followed through a step undone between the refused ones,
    // through one refused for a loop, and with one refused on each stack
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "dd",
        &[(
            ":append 1 w<CR>\nggdd",
            "uuuGp",
            (
                &[("A id:a\nZ w\nY dep:a\n", None), ("\nZ w\nY more\n", None)],
                "\nZ dep:a\nY more\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    (
        "A id:a\nZ id:z dep:a dep:b\nY dep:a\nB id:b\n",
        "dd",
        &[(
            ":untag 1 dep:b<CR>\nggdd",
            "uuuGp",
            (
                &[
                    ("A id:a\nZ id:z\nY dep:a\nB id:b\n", None),
                    ("\nZ id:z\nY more\nB id:b dep:z\n", None),
                ],
                "\nZ id:z dep:a\nY more\nB id:b dep:z\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    (
        "A id:a\nZ dep:a\nY dep:a\nD\n",
        "dd",
        &[(
            "\nggdd:append 1,3 w<CR>u",
            "u<C-r>uGp",
            (
                &[
                    ("A id:a\nZ\nY dep:a\nD\n", None),
                    ("\nZ\nY more\nD more\n", None),
                ],
                "\nZ dep:a\nY more\nD more\nA id:a\nZ w\nD w\n",
                "moved 3 tasks; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // a step that wrote only a priority owes no text
    (
        "A id:a\nZ dep:a\nD\nE\n",
        "dd",
        &[(
            "\n:pri 3,4 B<CR>",
            "u",
            (
                &[
                    ("A id:a\nZ\nD dep:a\nE\n", None),
                    ("A id:a\nZ\n(B) D dep:a\n(B) E more\n", None),
                ],
                "A id:a\nZ\n(B) D dep:a\n(B) E more\n",
                "can't undo: the list changed — look again",
            ),
        )],
    ),
    // an id is the line's own only outside of quotes
    (
        "`q id:b r` A id:a\nB id:b\nY dep:a\nZ dep:b\n",
        "Vjd",
        &[(
            "",
            "Gp",
            (
                &[],
                "\n\nY dep:a\nZ dep:b\n`q id:b r` A id:a\nB id:b\n",
                "moved 2 tasks; relinked 1, 2",
            ),
        )],
    ),
    // a later cut does not take the dependent that a paste took, to go with
    // it once its undo is refused for a loop
    (
        "A id:a dep:b\nZ id:z dep:a\nB id:b\n",
        "ggyy",
        &[(
            ":del 1<CR>\nGp\n:del 3<CR>\nu",
            "uGp",
            (
                &[
                    ("\nZ w id:z\nB id:b\n", None),
                    ("\nZ w id:z dep:a\nB id:b\nA id:a dep:b\n", None),
                    ("\nZ w id:z\nB id:b dep:z\n\n", None),
                    ("\nZ w id:z\nB id:b\nA id:a dep:b\n", None),
                ],
                "\nZ w id:z dep:a\nB id:b\nA id:a dep:b\n",
                "moved 1 task; relinked 1",
            ),
        )],
    ),
    // two alike are two, and so is one of two that was not cut again
    (
        "A id:a\nZ dep:a\nZ dep:a\n",
        "dd",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a\nZ dep:a\nZ dep:a\n", None),
                    ("\nZ more\nZ less\n", None),
                ],
                "\nZ more\nZ less\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    (
        "A id:a\nZ dep:a\nD\n",
        "dd",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[("A id:a\nZ\nZ dep:a\n", None), ("x\nZ 1\nZ 2\n", None)],
                "x\nZ 1\nZ 2\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    (
        "A id:a\nZ dep:a\nY dep:a\nD\n",
        "dd",
        &[
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("A id:a\nZ dep:a\nY\nD\n", None),
                        ("x\nZ 1\nY 1\nD\n", None),
                    ],
                    "x\nZ 1\nY 1\nD\nA id:a\n",
                    "moved 1 task; 2 dependents of a changed since; dep:a \
                     not restored",
                ),
            ),
            // its words tell it before its place does
            (
                "\nggdd",
                "uuGp",
                (
                    &[
                        ("A id:a\nW dep:a\nZ dep:a\nD\n", None),
                        ("x\nW 1\nZ 1\nD\n", None),
                    ],
                    "x\nW 1\nZ 1\nD\nA id:a\n",
                    "moved 1 task; 3 dependents of a changed since; dep:a \
                     not restored",
                ),
            ),
        ],
    ),
    // the first yank held through the cuts
    (
        "A id:a\nZ dep:a\n",
        "ggyy",
        &[
            (
                ":del 1<CR>\n:del 1<CR>",
                "Gp",
                (
                    &[("A id:a\nZ dep:a\n", None), ("\nZ\n", None)],
                    "\nZ dep:a\nA id:a\n",
                    "moved 1 task; relinked 1",
                ),
            ),
            (
                ":del 1<CR>\n:del 1<CR>\n:del 1<CR>",
                "Gp",
                (
                    &[
                        ("A id:a\nZ dep:a\n", None),
                        ("A id:a\nZ dep:a\n", None),
                        ("\nZ\n", None),
                    ],
                    "\nZ dep:a\nA id:a\n",
                    "moved 1 task; relinked 1",
                ),
            ),
            (
                ":del 1<CR>\n:del 1<CR>",
                "uGp",
                (
                    &[("A id:a\nZ dep:a\n", None), ("\nZ\n", None)],
                    "A id:a\nZ dep:a\n2026-09-29 A id:t001\n",
                    "pasted 1 task",
                ),
            ),
            (
                ":del 1<CR>\n\n:del 2<CR>",
                "Gp",
                (
                    &[
                        ("A id:a\nZ w dep:a\n", None),
                        ("Q\nA id:a\nZ w dep:a\n", None),
                        ("Q\n\nZ w\n", None),
                    ],
                    "Q\n\nZ w dep:a\nA id:a\n",
                    "moved 1 task; relinked 2",
                ),
            ),
        ],
    ),
    (
        "A id:a\nZ dep:a\nD\n",
        "ggyy",
        &[
            (
                ":del 1<CR>\nggjJ:del 1<CR>",
                "Gp",
                (
                    &[("A id:a\nZ w dep:a\nD\n", None), ("\nD\nZ w\n", None)],
                    "\nD\nZ w dep:a\nA id:a\n",
                    "moved 1 task; relinked 2",
                ),
            ),
            // not another task that came to its place
            (
                ":del 1<CR>\n\n:tag 2 dep:a<CR>:del 1<CR>",
                "Gp",
                (
                    &[
                        ("A id:a\nZ w dep:a\nD\n", None),
                        ("A id:a\nD\n", None),
                        ("\nD\n", None),
                    ],
                    "\nD dep:a\nA id:a\n",
                    "moved 1 task; relinked 1; a dependent of a changed \
                     since; dep:a not restored",
                ),
            ),
        ],
    ),
    // the one whose line is known is taken by its number, and not the other
    (
        "A id:a\nZ dep:a\nZ due:2026-10-09 dep:a\n",
        "ggyy",
        &[(
            ":del 1<CR>\nGoA id:a<CR><Esc>:append 1 dep:a<CR>:del 3<CR>",
            "Gp",
            (
                &[
                    ("\nZ\nZ w due:2026-10-09\n", None),
                    ("\nZ\nZ w due:2026-10-09\n\n", None),
                ],
                "\nZ dep:a\nZ w due:2026-10-09\n\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // one of two alike
    (
        "A id:a\nZ dep:a\nZ dep:a\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 1<CR>",
            "Gp",
            (
                &[("A id:a\nZ dep:a\nZ\n", None), ("\nZ\nZ\n", None)],
                "\nZ dep:a\nZ\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // the other one, whose line is known, does not take what it finds
    (
        "A id:a\nZ dep:a\nZ dep:q dep:a\nR id:q\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 1<CR>",
            "Gp",
            (
                &[
                    ("A id:a\nZ\nQ\nZ dep:a\nR id:q\n", None),
                    ("\nZ\nQ\nZ\nR id:q\n", None),
                ],
                "\nZ dep:a\nQ\nZ dep:a\nR id:q\nA id:a\n",
                "moved 1 task; relinked 1, 3",
            ),
        )],
    ),
    // the lower line lost first
    (
        "A id:a\nX\nY dep:a\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 1<CR>\n:del 1<CR>",
            "Gp",
            (
                &[
                    ("A id:a\nX dep:a\nY w\n", None),
                    ("A id:a\nX v dep:a\nY w dep:a\n", None),
                    ("\nX v\nY w\n", None),
                ],
                "\nX v dep:a\nY w dep:a\nA id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // cut on a line that an undone cut had found with other words
    (
        "A id:a\nX dep:a\nY\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 1<CR>u:replace 3 X dep:a<CR>:del 1<CR>",
            "Gp",
            (
                &[("A id:a\nX w\nY dep:a\n", None), ("\nX w\nX\n", None)],
                "\nX w\nX dep:a\nA id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // the line at its place taken out, then another at the end
    (
        "A id:a\nZ dep:a\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 2<CR>:del 1<CR>",
            "uGp",
            (
                &[("A id:a\nQ\nZ dep:a\n", None), ("N\n\n\nZ\n", None)],
                "N\nA id:a\n\nZ dep:a\n2026-09-29 A id:t001\n",
                "pasted 1 task",
            ),
        )],
    ),
    // two whose place one line has
    (
        "A id:a\nX dep:a\nY dep:a\n",
        "ggyy",
        &[(
            ":del 1<CR>\n\n\n:del 3<CR>",
            "Gp",
            (
                &[
                    ("A id:a\nX w dep:a\nY\n", None),
                    ("X v dep:a\nY\n", None),
                    ("X v dep:a\nZ dep:a\nA id:a\n", None),
                    ("X v\nZ\n\n", None),
                ],
                "X v dep:a\nZ dep:a\n\nA id:a\n",
                "moved 1 task; relinked 1, 2; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // one cut twice stands at the place of a lost one, with the words that
    // its first cut left
    (
        "2026-09-29 A id:a\nB dep:a\nC dep:a\nE\n",
        "dd",
        &[(
            ":append 1 +x<CR>GoA id:a<CR><Esc>:append 1 dep:a<CR>\
             :append 2 dep:a<CR>:del 4<CR>gg",
            "A<BS><BS><BS><CR><Esc>Gp",
            (
                &[("\nC\nB +x\nC\nE\n\n", None)],
                "\nC\nB dep:a\nC\nE\n\n2026-09-29 A id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // two that each have the line the other had
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "dd",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[("A id:a\nY w dep:a\nZ dep:a\n", None), ("\nZ\n", None)],
                "\nZ dep:a\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a is gone; a \
                 dependent of a changed since; dep:a not restored",
            ),
        )],
    ),
    (
        "A id:a dep:b\nZ id:z dep:a\nN\nB id:b\n",
        "dd",
        &[(
            "\nggdd\nggdd",
            "uuuGp",
            (
                &[
                    ("A id:a dep:b\nZ w id:z dep:a\nN dep:a\nB id:b\n", None),
                    ("A id:a dep:b\nZ id:z\nN v dep:a\nB id:b\n", None),
                    ("\nZ w id:z\nN\nB id:b dep:z\n", None),
                ],
                "\nZ w id:z\nN\nB id:b dep:z\nA id:a dep:b\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // the undo of the last cut gave their links back, as after one cut
    (
        "A id:a\nZ dep:a\nY dep:a\nQ\n",
        "ggyy",
        &[(
            ":del 1<CR>\n:del 1<CR>u",
            "Gp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\nQ\n", None),
                    ("\n\n\nQ\n", None),
                ],
                "\n\n\nQ\nA id:a\n",
                "moved 1 task",
            ),
        )],
    ),
    // a cut refused, the one before it undone, then the paste before that:
    // each has its link back, and lost it again
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "ggyy",
        &[(
            ":del 1<CR>Gp:del 3<CR>\n:del 1<CR>",
            "uuuGp",
            (
                &[("A id:a\nZ dep:a\nY dep:a v\n", None), ("\nZ\nY\n", None)],
                "\nZ dep:a\nY dep:a\nA id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // the later cut undone, then the paste before it
    (
        "A id:a\nZ dep:a\n",
        "dd",
        &[(
            "",
            "Gp:del 2<CR>uuGp",
            (&[], "\nZ dep:a\nA id:a\n", "moved 1 task; relinked 1"),
        )],
    ),
    // a yank after the later cut, which took them again once a paste had given
    // their links back
    (
        "A id:a\nZ dep:a\nY dep:a\nN\n",
        "dd",
        &[(
            "Gp4Gdd",
            "u1GyyuuGp",
            (
                &[("\nZ v\nY\nN\n\n", None)],
                "\nZ v\nY dep:a\nN\n\nA id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // and one that only the later cut took: it took out the same line again
    (
        "A id:a\nZ dep:a\nY\nN\n",
        "dd",
        &[(
            "\nggdd",
            "u2GyyuGp",
            (
                &[
                    ("A id:a\nZ v dep:a\nY dep:a\nN\n", None),
                    ("\nZ v\nY w\nN\n", None),
                ],
                "\nZ v dep:a\nY w\nN\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // a paste undone before the later cut says nothing of its undo
    (
        "A id:a\nZ dep:a\nQ\n",
        "dd",
        &[(
            "Gpu\n:del 1<CR>u",
            "Gp",
            (
                &[("A id:a\nZ dep:a\nQ\n", None), ("\n\nQ\n", None)],
                "\n\nQ\nA id:a\n",
                "moved 1 task",
            ),
        )],
    ),
    // of two that fit one line, the one cut last is on it
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "dd",
        &[(
            "\nggdd\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a\nY dep:a\nZ w\n", None),
                    ("A id:a\nZ dep:a w\nY w\n", None),
                    ("\n\nY w\n", None),
                ],
                "\n\nY w\nA id:a\n",
                "moved 1 task; a dependent of a is gone",
            ),
        )],
    ),
    // an undone paste finds each of two alike once, whatever cuts had it
    (
        "A id:a\nZ dep:a\nZ dep:a\nY dep:a\nN\n",
        "dd",
        &[(
            "\nggdd\nuuGp\n",
            "uGp",
            (
                &[
                    ("A id:a\nZ dep:a\nZ dep:a\nY dep:a\nN\n", None),
                    ("\nZ\nZ\nN\nN\n", None),
                    (
                        "\nZ dep:a\nZ dep:a\nZ dep:a\nY dep:a\nN\nA id:a\n",
                        None,
                    ),
                    ("\nZ dep:a\nZ dep:a\nN\nY dep:a\nA id:a\n", None),
                ],
                "\nZ dep:a\nZ dep:a\nN\nY dep:a\nA id:a\n",
                "moved 1 task; relinked 1, 2; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // the cut before is followed too, though its own step was refused
    (
        "A id:a\nZ dep:a\nY dep:a\nN\n",
        ":del 1<CR>",
        &[(
            "\nggdd",
            "uuGp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\nN\n", None),
                    ("\nZ v\nY\nN\n", None),
                ],
                "\nZ v\nY dep:a\nN\nA id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // the undo of the last cut refused for a loop: its links follow it, past
    // a cut before it that reads none of its dependents
    (
        "A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n",
        ":del 1<CR>",
        &[(
            "\n:del 1<CR>",
            "uuGp",
            (
                &[
                    (
                        "A id:a dep:b\nY dep:a\nZ id:z dep:a\nB id:b dep:z\n",
                        None,
                    ),
                    ("\nY\nZ id:z\nB id:b dep:z\n", None),
                ],
                "\nY dep:a\nZ id:z\nB id:b dep:z\nA id:a dep:b\n",
                "moved 1 task; relinked 1; 2 → 4 → 3 → 2 would be a \
                 dependency cycle; dep:a not restored",
            ),
        )],
    ),
    // and the link that closes none goes back
    (
        "A id:a dep:b\nZ id:z dep:a w\nY dep:a\nB id:b\n",
        ":del 1<CR>",
        &[(
            "\n:del 1<CR>",
            "uuGp",
            (
                &[
                    ("A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n", None),
                    ("\nZ id:z w\nY\nB id:b dep:z\n", None),
                ],
                "\nZ id:z w\nY dep:a\nB id:b dep:z\nA id:a dep:b\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // and one undone before that cut does not keep the last from telling it
    (
        "A id:a dep:b\nZ id:z dep:a\nB id:b\n",
        "dd",
        &[(
            "\n:del 1<CR>u:del 1<CR>",
            "uGp",
            (
                &[
                    ("A id:a dep:b\nZ id:z dep:a\nB id:b\n", None),
                    ("\nZ id:z\nB id:b dep:z\n", None),
                ],
                "\nZ id:z\nB id:b dep:z\nA id:a dep:b\n",
                "moved 1 task; 1 → 3 → 2 → 1 would be a dependency cycle; \
                 dep:a not restored",
            ),
        )],
    ),
    // a copy pasted once the last cut is undone, and that paste undone
    (
        "A id:a\nZ dep:a\nN\n",
        "dd",
        &[(
            "\n:del 1<CR>",
            "uGpuGp",
            (
                &[("A id:a\nZ dep:a\nN\n", None), ("\nZ\nN\n", None)],
                "A id:a\nZ dep:a\nN\n2026-09-29 A id:t002\n",
                "pasted 1 task",
            ),
        )],
    ),
    // the last of two cuts and the paste between undone, the paste redone
    (
        "A id:a\nZ dep:a\nN\n",
        "ddGp:del 3<CR>",
        &[(
            "uu<C-r>:del 3<CR>",
            "Gp",
            (
                &[("\nZ w\nN\n\n", None)],
                "\nZ w\nN\n\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // the same, both undone, then the undo of the first cut refused
    (
        "A id:a\nZ dep:a\nN\n",
        "ddGp:del 3<CR>",
        &[(
            "uu",
            "uGp",
            (
                &[("\nZ w\nN\n", None)],
                "\nZ w\nN\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // of two with one text, two cuts held to have left others on a line
    (
        "A id:a\nZ dep:a\nZ dep:a\nY dep:a\nN\n",
        "dd",
        &[(
            "\nggdd\n:del 2<CR>",
            "uu<C-r>Gp",
            (
                &[
                    ("A id:a\nZ dep:a\nZ w\nY dep:a\nN\n", None),
                    ("New\nA id:a\nZ dep:a\nZ dep:a\nY dep:a\nN\n", None),
                    ("New\n\nZ\n\nY\nN\n", None),
                ],
                "New\n\nZ dep:a\n\nY dep:a\nN\nA id:a\n",
                "moved 1 task; relinked 2, 3; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // one deleted is not the new task with its words
    (
        "Z dep:a\nY dep:a\nA id:a\nN\n",
        "3Gdd",
        &[(
            ":del 1<CR>\n:del 4<CR>",
            "Gp",
            (
                &[
                    ("Z dep:a\nN\nY dep:a\nA id:a\nY dep:a\n\nN\n", None),
                    ("Z\nN\nY\n\nY\n\nN\n", None),
                ],
                "Z dep:a\nN\nY dep:a\n\nY dep:a\n\nN\nA id:a\n",
                "moved 1 task; relinked 1, 3, 4; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // the first cut redone knows the line that the second one lost
    (
        "A id:a\nZ dep:a\nN\n",
        "dd",
        &[(
            "\n:del 1<CR>",
            "uu<C-r>Gp",
            (
                &[("A id:a\nZ dep:a w\nN\n", None), ("\nZ\nN\n", None)],
                "\nZ dep:a\nN\nA id:a\n",
                "moved 1 task; relinked 1",
            ),
        )],
    ),
    // it takes the link of each task again, also where it held only one
    (
        "A id:a\nZ dep:a\nY dep:a\nN\n",
        ":del 1<CR>",
        &[(
            "\n:del 1<CR>",
            "uu<C-r>Gp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a v\nN\n", None),
                    ("\nZ\nY\nN\n", None),
                ],
                "\nZ dep:a\nY dep:a\nN\nA id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // a new cut keeps one that has not waited there before, by its line
    (
        "A id:a\nZ dep:a\nY dep:a\nN\n",
        "dd",
        &[(
            "u",
            ":del 1<CR>Gp",
            (
                &[("A id:a\nY v dep:a\nZ dep:a\nN\n", None)],
                "\nY v dep:a\nZ dep:a\nN\nA id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // a cut redone leaves a later one that a redo can bring back as it is
    (
        "A id:a\nZ dep:a\nY dep:a\nN\n",
        "dd",
        &[(
            "",
            "Gp:del 4<CR>uuu<C-r>:append 1 +y<CR>Gp",
            (
                &[],
                "\nZ +y\nY dep:a\nN\nA id:a\n",
                "moved 1 task; relinked 2; 1 changed since; dep:a not restored",
            ),
        )],
    ),
    // and a paste that a redo can bring back: once it did, the link is given
    (
        "A id:a\nZ dep:a\nN\n",
        "dd",
        &[(
            "",
            ":append 1 +x<CR>Gpuuu<C-r><C-r><C-r>Gp",
            (
                &[],
                "\nZ +x\nN\nA id:a\n2026-09-29 A id:t001\n",
                "pasted 1 task",
            ),
        )],
    ),
    // a cut whose link a paste gave back does not tell what the task reads
    (
        "A id:a\nZ dep:a\nN\n",
        "yy",
        &[(
            "",
            ":del 1<CR>Gp:append 1 +x<CR>:del 3<CR>:untag 1 +x<CR>Gp",
            (
                &[],
                "\nZ\nN\n\nA id:a\n",
                "moved 1 task; 1 changed since; dep:a not restored",
            ),
        )],
    ),
    // a cut undone before the last one leaves the task to that one
    (
        "A id:a\nB id:b\n\nY dep:a\nN\n",
        "dd",
        &[(
            "\n\n:del 1<CR>\n:del 1<CR>u\n:del 1<CR>",
            "uu3GyyuGp",
            (
                &[
                    ("A id:a\nB id:b\nZ dep:a dep:b\nY\nN\n", None),
                    ("A id:a\nY\nZ dep:a dep:b\nB id:b\nN\n", None),
                    ("A id:a\nB id:b\nZ dep:a dep:b\nY dep:a\nN\n", None),
                    ("A id:a\n\nZ dep:a dep:b\nB id:b\nN\n", None),
                    ("\n\nB id:b\nZ dep:b\nN\n", None),
                ],
                "\n\nB id:b\nZ dep:b\nN\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // the cut refused is the yank's own, which has seen its line go: a new
    // one with the words is not it
    (
        "A id:a\nZ dep:a\nY dep:a\nN\n",
        "dd",
        &[(
            "\nggdd\n",
            "uGp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\nN\n", None),
                    ("\n\nY\nN\n", None),
                    ("\nZ\nY w\nN\n", None),
                ],
                "\nZ\nY w\nN\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // the same of one followed since an edit took off a link to its other id
    (
        "A id:a\nB id:b\nZ dep:a\nX dep:a\nY\nN\n",
        "dd",
        &[(
            "\n:del 1,2<CR>\n\n",
            "GyyuGp",
            (
                &[
                    ("A id:a\nB id:b\nZ dep:a\nX dep:a\nY\nN\n", None),
                    ("\n\nZ\nX\nY dep:b\nN\n", None),
                    ("\n\n\nX\nY\nN\n", None),
                    ("\n\nZ\nX w\nY\nN\n", None),
                ],
                "\n\nZ\nX w\nY\nN\nA id:a\nB id:b\n",
                "moved 2 tasks; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // a paste refused for a loop is done once its link is taken off
    (
        "A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n",
        "dd",
        &[(
            "\nggdd",
            "u2GyyuGp:undep 3 on 1<CR>Gp",
            (
                &[
                    ("A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n", None),
                    ("\nZ id:z\nY w\nB id:b dep:z\n", None),
                ],
                "\nZ id:z dep:a\nY w\nB id:b\nA id:a dep:b\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // A task two cuts took the link of waits once, though its words are
    // new since its cut came back.
    (
        "A id:a\nZ dep:a\n",
        "1Gdd",
        &[(
            "\n1GddGp2Gdduu",
            "uGp",
            (
                &[("A id:a\nZ dep:a\n", None), ("\nZ w\n", None)],
                "\nZ w\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // So does one that is on another line since.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n1GddGp\n4Gdduu",
            "uGp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("New\n\nZ dep:a\nY dep:a\nA id:a\n", None),
                    ("New\n\nZ w\nY\n", None),
                ],
                "New\n\nZ w\nY dep:a\nA id:a\n",
                "moved 1 task; relinked 3; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // So do two with the same words.
    (
        "A id:a\nZ dep:a\nZ dep:a\n",
        "1Gdd",
        &[(
            "\n1GddGp3Gdduu",
            "uGp",
            (
                &[("A id:a\nZ dep:a\nZ dep:a\n", None), ("\nZ\nZ w\n", None)],
                "\nZ\nZ w\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // Of two with the same words, each left by a cut of its own, the one
    // of the last cut waits.
    (
        "A id:a\nZ dep:a\nZ\nN\n",
        "1Gyy1Gdd",
        &[(
            "\n1GddGp4Gdduu",
            "uGp",
            (
                &[
                    ("A id:a\nZ\nZ dep:a\nN\n", None),
                    ("\nZ v\nZ w\nN\n", None),
                ],
                "\nZ v\nZ w\nN\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // One of two with the same words is gone, and the other is still on
    // its line.
    (
        "A id:a\nZ dep:a\nZ dep:a\n",
        "1Gdd",
        &[(
            "\n1GddGp2Gdduu",
            "uGp",
            (
                &[("A id:a\nZ dep:a\n", None), ("\n", None)],
                "\nA id:a\n",
                "moved 1 task; a dependent of a is gone",
            ),
        )],
    ),
    // A line put above moves the one that waits, and then that is done.
    (
        "A id:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n1GddGp2Gdduu\n",
            "uGp",
            (
                &[
                    ("A id:a\nY dep:a\n", None),
                    ("New\n\nY\n", None),
                    ("New\n\n\n", None),
                ],
                "New\n\n\nA id:a\n",
                "moved 1 task; a dependent of a is gone",
            ),
        )],
    ),
    // One of them waits for the second cut only.
    (
        "A id:a\nZ dep:a\nX dep:a\n",
        "1Gdd",
        &[(
            "\n:del 1<CR>Gp3Gdduu",
            "uuGp",
            (
                &[("A id:a\nZ dep:a\nX\n", None), ("\nZ v\nX\n", None)],
                "\nZ v\nX dep:a\nA id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // A paste undone took the link of one that is done, which the cut
    // before it had.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        ":del 1<CR>",
        &[(
            "\n1Gdd",
            "Gp2GdduuuGp",
            (
                &[("A id:a\nZ dep:a\nY dep:a\n", None), ("\nZ\n\n", None)],
                "\nZ dep:a\n\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a is gone",
            ),
        )],
    ),
    // Each of three cuts left the one with new words something else.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        ":del 1<CR>",
        &[(
            "\n1Gdd\n:del 1<CR>:append 1 w<CR>Gp",
            "uuuuuGp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("A id:a\nZ dep:a v\nY dep:a\n", None),
                    ("\nZ v w\nY dep:a\n\n", None),
                ],
                "\nZ v\nY dep:a\n\nA id:a\n",
                "moved 1 task; 1 changed since; dep:a not restored",
            ),
        )],
    ),
    // Both have new words, and a yank between is no cut of theirs.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "",
        &[(
            "\n:del 1<CR>\n:del 1<CR>\n1Gdd\n:del 1<CR>",
            "uuu2GyyuGp",
            (
                &[
                    ("A id:a\n\nY dep:a\n", None),
                    ("A id:a\nZ dep:a\n\n", None),
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("\nZ w\nY v\n", None),
                ],
                "\nZ w\nY v\nA id:a\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // The line of one that is gone holds another that waits.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        ":del 1<CR>",
        &[(
            "\n1Gdd\n",
            ":del 1<CR>Gp",
            (
                &[
                    ("A id:a\nY dep:a\n", None),
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("A id:a\nZ dep:a\n\n", None),
                ],
                "\nZ dep:a\n\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // One has new words before the last cut, the other after it.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n1Gdd\n\n:del 2<CR>",
            "uuuGp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("A id:a\nZ dep:a w\nY dep:a\n", None),
                    ("New\nA id:a\nZ dep:a w\nY dep:a\n", None),
                    ("New\n\nZ w\nY w\n", None),
                ],
                "New\n\nZ dep:a w\nY w\nA id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // Two change places, one of them with an id of its own.
    (
        "A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n",
        "",
        &[(
            "\n1Gdd\n1Gddu\n1Gdd",
            "uuGp",
            (
                &[
                    (
                        "A id:a dep:b\nZ id:z dep:a v\nY dep:a\nB id:b dep:z\n",
                        None,
                    ),
                    ("A id:a dep:b\nY\nZ id:z dep:a\nB id:b\n", None),
                    ("A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n", None),
                    ("\nY\nZ id:z\nB id:b\n", None),
                ],
                "\nY\nZ id:z\nB id:b\nA id:a dep:b\n",
                "moved 1 task; 2 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // One waits for three cuts, and the other has new words twice.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n1Gdd\n1Gdd",
            "uu:append 2 t<CR>uuGp",
            (
                &[
                    ("A id:a\nZ\nY dep:a\n", None),
                    ("A id:a\nZ\nY dep:a\n", None),
                    ("\nZ\nY v\n", None),
                ],
                "\nZ dep:a\nY v\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // Five cuts, each of which left others waiting.
    (
        "A id:a\nY dep:a\nX dep:a\nZ dep:a\n",
        ":del 1<CR>",
        &[(
            "\n:del 1<CR>\n:del 1<CR>\n1Gdd\n:del 1<CR>",
            "uuuGp",
            (
                &[
                    ("A id:a\n\nX dep:a\nZ dep:a v\n", None),
                    ("A id:a\nX dep:a\nZ dep:a\n", None),
                    ("A id:a\nY dep:a\nX dep:a\nZ dep:a\n", None),
                    ("A id:a\nY dep:a\nX dep:a\nZ dep:a\n", None),
                    ("\nZ\nX\nY\n", None),
                ],
                "\nZ\nX\nY\nA id:a\n",
                "moved 1 task; 3 dependents of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // Four cuts with a paste among them: two are undone, and one that
    // waited is gone.
    (
        "A id:a\nY dep:a\nX dep:a\n",
        ":del 1<CR>",
        &[(
            "\n2Gdd\nGp5Gdd\n1Gdd",
            "uuGp",
            (
                &[
                    ("New\nA id:a\nY dep:a\nX dep:a\n", None),
                    ("New\nNew\n\nY\nX\n", None),
                    ("A id:a\nY dep:a\nX dep:a\n", None),
                    ("\nY\n", None),
                ],
                "\nY dep:a\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a is gone",
            ),
        )],
    ),
    // The two change places once the third cut and the paste before it are
    // undone.
    (
        "A id:a\nY dep:a\nX dep:a\n",
        "1Gdd",
        &[(
            "\n1Gdd\nGp3Gdduu\n",
            "uuGp",
            (
                &[
                    ("A id:a\nY dep:a\nX dep:a\n", None),
                    ("\nY v\nX\n", None),
                    ("\nNew\nX\nY v\n", None),
                    ("Other\nNew\nX\nY v\n", None),
                ],
                "Other\nNew\nX dep:a\nY v\nA id:a\n",
                "moved 1 task; relinked 3; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // One has its link again by another hand between the undos, and then
    // the other is done.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n1GddGp3Gdduu\nu",
            "uGp",
            (
                &[
                    ("A id:a\nZ dep:a\nY dep:a\n", None),
                    ("\nZ dep:a\nY\n", None),
                    ("\nZ dep:a\n\n", None),
                ],
                "\nZ dep:a\n\nA id:a\n",
                "moved 1 task; a dependent of a is gone; a dependent of a \
                 changed since; dep:a not restored",
            ),
        )],
    ),
    // A cut after an undone cut and paste gives back each link it took,
    // with new words in between or not.
    (
        "A id:a\nZ dep:a\nX dep:a\n",
        "1GddGpuu",
        &[(
            "",
            ":del 1<CR>Gp",
            (
                &[("A id:a\nZ dep:a w\nX dep:a\n", None)],
                "\nZ dep:a w\nX dep:a\nA id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // A cut that takes a link again gives it back, though the yank knew
    // the task by the cut before the paste undone.
    (
        "A id:a\nZ dep:a\nY dep:a\nX dep:a\n",
        "1Gyy",
        &[(
            "\n\n:del 2<CR>Gpu\nu\n:del 1<CR>",
            "Gp",
            (
                &[
                    ("A id:a\nX dep:a\nY dep:a\nZ dep:a\n", None),
                    ("New\nA id:a\nX dep:a\nY dep:a\nZ dep:a\n", None),
                    ("New\nNew\n\nX\nY\nZ\n", None),
                    ("A id:a\nZ dep:a\nY dep:a\nX dep:a\n", None),
                    ("New\n\nZ\nY\nX\n", None),
                ],
                "New\n\nZ dep:a\nY dep:a\nX dep:a\nA id:a\n",
                "moved 1 task; relinked 2, 3, 4",
            ),
        )],
    ),
    // Two that waited apart and are on one line once an undo finds the
    // first are one task.
    (
        "A id:a\nY dep:a\nZ\nZ dep:a\n",
        "1Gdd",
        &[(
            "\nGp3GddGp3Gdduuu\n1GddGp4Gddu\n",
            "uuuuGp",
            (
                &[
                    ("\nY\nZ\n", None),
                    ("A id:a\nY dep:a\nZ\nZ dep:a\n", None),
                    ("\nY dep:a\nZ\nA id:a\n", None),
                    ("\nY dep:a\nZ dep:a\nA id:a\n", None),
                ],
                "\nY dep:a\nZ dep:a\nA id:a\n",
                "moved 1 task; relinked 1, 2",
            ),
        )],
    ),
    // A cut that finds a lost task in its place, with its text, is a cut
    // of that task.
    (
        "A id:a\nZ dep:a w\nY dep:a v\n",
        "1Gdd",
        &[(
            "\n1GddGpuu\n1Gdd",
            "uuGp",
            (
                &[
                    ("A id:a\nZ dep:a w\nY dep:a v t\n", None),
                    ("A id:a\nZ dep:a w\nY dep:a v\n", None),
                    ("\n\nY v\n", None),
                ],
                "\n\nY dep:a v\nA id:a\n",
                "moved 1 task; relinked 1; a dependent of a is gone",
            ),
        )],
    ),
    // Two yanks that lost a task in one place, each with its own name for
    // it, have one task.
    (
        "A id:a\nZ dep:a w\n",
        "1Gdd",
        &[(
            "\n1Gddu\n:del 1<CR>",
            "uuGp",
            (
                &[
                    ("A id:a\nZ dep:a w\n", None),
                    ("A id:a\nZ dep:a w v\n", None),
                    ("\nZ v\n", None),
                ],
                "\nZ v\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // A task that is lost is not taken for another that a later cut left
    // in its place.
    (
        "A id:a\nY z dep:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n:del 1<CR>:del 1 z<CR>",
            "Gp",
            (
                &[
                    ("A id:a\nY z dep:a\nY dep:a w\n", None),
                    ("New\n\nY\nY w\n", None),
                ],
                "New\n\nY\nY dep:a w\nA id:a\n",
                "moved 1 task; relinked 3; 2 changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // What is followed for a step is let go of with the last step it is
    // for.
    (
        "A id:a\nY dep:a v\n",
        ":del 1<CR>",
        &[(
            "\n1GddGpuu\nGp\n1Gdd",
            "uuuGp",
            (
                &[
                    ("A id:a\nY dep:a v\n", None),
                    ("A id:a\nY v dep:a\n", None),
                    ("A id:a\nY dep:a v\n", None),
                    ("\nY v dep:a\n", None),
                ],
                "\nY v dep:a\nA id:a\n",
                "moved 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // A link given back by a step is waited for again once that step and
    // the cut after it are undone.
    (
        "A id:a\nZ dep:a w\nY\n",
        "1Gdd",
        &[(
            "\n:append 2 dep:a<CR>:del 1<CR>uu",
            "Gp",
            (
                &[("A id:a\nZ w\nY\n", None), ("A id:a\nY\nZ w\n", None)],
                "A id:a\nY\nZ w\n2026-09-29 A id:t001\n",
                "pasted 1 task; a dependent of a changed since; dep:a not \
                 restored",
            ),
        )],
    ),
    // Each of two lines cut has its own dependents back where a later cut
    // took their links off again.
    (
        "W dep:b\nB id:b\nA id:a\nZ dep:a\nY dep:a\n",
        ":del 2,3<CR>",
        &[(
            "\n:del 2,3<CR>\n2GVjd",
            "uu3GyyuGp",
            (
                &[
                    ("W dep:b\nB id:b\nA id:a\nZ dep:a\nY dep:a\n", None),
                    ("W dep:b\nB id:b\nA id:a\nZ dep:a\nY dep:a v\n", None),
                    ("W\n\n\nZ w\nY v\n", None),
                ],
                "W dep:b\n\n\nZ w\nY dep:a v\nB id:b\nA id:a\n",
                "moved 2 tasks; relinked 1, 3; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
    // What a refused undo left is told of with the lines pasted where the
    // clipboard holds another text.
    (
        "A id:a\nB id:b dep:a\nZ dep:a dep:b\n",
        "1GVjd",
        &[(
            "\n:del 1<CR>\nuu",
            "\nGp",
            (
                &[
                    ("A id:a\nB id:b dep:a\nZ dep:a dep:b\n", None),
                    ("\nB id:b\nZ dep:b v\n", None),
                    ("A id:a\nB id:b dep:a\nZ dep:a dep:b\n", None),
                ],
                "A id:a\nB id:b dep:a\nZ dep:a dep:b\n2026-09-29 A \
                 id:t001\n2026-09-29 B dep:a id:t002\n",
                "pasted 2 tasks; 2 dependents of a changed since; dep:a not \
                 restored; a dependent of b changed since; dep:b not restored",
            ),
        )],
    ),
    // Two yanks have another name each for the one on a line that is given
    // its link again by hand.
    (
        "A id:a\nZ dep:a\nY dep:a\n",
        "1Gdd",
        &[(
            "\n:del 1<CR>Gpu\nu",
            "<C-r>Gp",
            (
                &[
                    ("A id:a\nZ\nY dep:a\n", None),
                    ("\nZ dep:a\nY\n", None),
                    ("A id:a\nZ\nY dep:a\n", None),
                ],
                "\nZ\nY dep:a\nA id:a\n",
                "moved 1 task; relinked 2; a dependent of a changed since; \
                 dep:a not restored",
            ),
        )],
    ),
    // A link that would close a loop, which two refused undos did not
    // lose, stops the paste.
    (
        "A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n",
        "1Gdd",
        &[(
            "\n1Gdd",
            "u3GyyuGp",
            (
                &[
                    ("A id:a dep:b\nZ id:z dep:a\nY dep:a\nB id:b\n", None),
                    ("\nZ id:z\nY v\nB id:b dep:z\n", None),
                ],
                "\nZ id:z\nY v\nB id:b dep:z\n",
                "1 → A → 3 → 1 would be a dependency cycle — use :undep 3 on \
                 1 first",
            ),
        )],
    ),
    // Of two with the same words, a refused undo and the paste undone after
    // it lose neither line.
    (
        "Z dep:a\nZ dep:a\nA id:a\n",
        "3Gyy:del 3<CR>Gp:del 3<CR>",
        &[(
            "\n3Gyy:del 3<CR>",
            "uuuGp",
            (
                &[("Z dep:a\nZ dep:a w\nA id:a\n", None), ("Z\nZ\n\n", None)],
                "Z dep:a\nZ dep:a\n\nA id:a\n",
                "moved 1 task; relinked 1, 2; a dependent of a changed \
                 since; dep:a not restored",
            ),
        )],
    ),
];

//! The order of the tasks a message lists: that of their rows.

/// Rows of `a_message_names_tasks_by_their_place`, over lists a sort draws
/// in another order than the file has: each list a message says is in the
/// order of the rows, not of the file or of the tags, and what no row shows
/// comes after them.
pub(super) const IN_ROWS: [super::after_a_copy::Said; 12] = [
    (WAITERS, "", "sGdd", "3 deleted; unblocked 1, 2"),
    (WAITERS, "", "sGddu", "undid: 3 deleted; unblocked 1, 2"),
    (
        WAITERS,
        "X\nA id:a\n(C) B dep:a\n(A) C dep:a\n",
        "sGdd",
        "3 deleted; unblocked 1, 2",
    ),
    (
        "A id:a\n(D) L t:2099-01-01 dep:a\n(C) B dep:a\n\
         (B) K t:2099-01-01 dep:a\n(A) C dep:a\n",
        "",
        "sGdd",
        "3 deleted; unblocked 1, 2, line 2, line 4",
    ),
    (
        "(C) A id:a\n(A) B id:b\nW started:2026-09-29T0800Z\n",
        "",
        "s:dep 3 on 2 1<CR>",
        "3 now waits for 2; 3 now waits for 1; 3 stopped: waits for 1, 2",
    ),
    (
        "A id:old/key\n(C) B dep:old/key\n(A) C dep:old/key\n",
        "",
        "s:id 3<CR>",
        "3 is now id:h8wz (was id:old/key); 1, 2 now wait for id:h8wz",
    ),
    // under a filter too, which hides H
    (
        "(C) A id:a +x\nH id:h\n(A) B id:b +x\nW +x dep:h dep:a dep:b\n",
        "",
        "/+x<CR>sGx",
        "task 3 is blocked by 1 (B), 2 (A), id:h (H) \
         — finish what it waits for first, or use :do 3 --ignore-blocked",
    ),
    (
        "(C) A id:k +x\nB id:k\n(B) C id:k +x\n(A) W +x\nD id:k +x\n",
        "",
        "/+x<CR>s:dep 1 on 3<CR>",
        "id:k is on 4 lines, also on 2, 4, line 2 \
         — <Esc>, then :id 3 gives one a new id",
    ),
    (
        "A id:a\n",
        "(C) X id:a\n(A) Y id:a\nZ\n",
        "sdd|u",
        "can't undo: the list changed — look again — id:a is now on 1, 2",
    ),
    // a loop is a path, not a list; the step that opens it lists
    (
        "(C) A id:a dep:w\n(A) B id:b dep:w\nW id:w dep:a dep:b\n",
        "",
        "sG<C-a>",
        "3 → 2 → 3 is a dependency cycle — use :undep 3 on 1 2 first",
    ),
    // several clauses of one task each are in the order typed, and
    // so are the tasks of a command
    ("(C) A\n(A) B\n", "", "s:do 2 1<CR>", "2 done: A; 1 done: B"),
    (
        "(C) A id:a\n(A) B id:b\nW dep:a dep:b\n(D) Q\n",
        "",
        "s:do 4 3<CR>",
        "task 4 is blocked by 1 (B), 2 (A) — finish what it waits for first, or use <Esc>, then :do 4 3 --ignore-blocked",
    ),
];
const WAITERS: &str = "A id:a\n(C) B dep:a\n(A) C dep:a\n";

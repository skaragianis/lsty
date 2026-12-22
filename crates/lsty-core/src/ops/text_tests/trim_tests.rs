//! What `prepend` and `del` trim off a line, bytes that are not text
//! included.

use super::{Op, call};
use crate::ops::test_util::folder;

/// Name, file bytes, call, file bytes after.
type Bytes = (&'static str, &'static [u8], Op, &'static [u8]);

const NON_UTF8: [Bytes; 11] = [
    (
        "prepend keeps a unicode space at the end",
        b"caf\xe9 x\xe3\x80\x80\n",
        Op::Prepend("X"),
        b"X caf\xe9 x\xe3\x80\x80\n",
    ),
    (
        "del keeps a unicode space at the end",
        b"caf\xe9 a \xe3\x80\x80\n",
        Op::Del("a"),
        b"caf\xe9 \xe3\x80\x80\n",
    ),
    (
        "prepend keeps a space before an invalid byte",
        b"a\xe3\x80\x80\xe9\n",
        Op::Prepend("X"),
        b"X a\xe3\x80\x80\xe9\n",
    ),
    (
        "prepend keeps a unicode space inside",
        b"\xe3\x80\x80caf\xe9\n",
        Op::Prepend("X"),
        b"X \xe3\x80\x80caf\xe9\n",
    ),
    (
        "del keeps a unicode space at the start",
        b"z \xe3\x80\x80\xffq\n",
        Op::Del("z"),
        b"\xe3\x80\x80\xffq\n",
    ),
    (
        "del makes one space after a unicode space at the start",
        b"\xe3\x80\x80  z q\n",
        Op::Del("z"),
        b"\xe3\x80\x80 q\n",
    ),
    (
        "prepend keeps a break at the end",
        b"w +p\xe2\x80\xa8\n",
        Op::Prepend("X"),
        b"X w +p\xe2\x80\xa8\n",
    ),
    (
        "del keeps a break at the end of an id",
        b"a y id:ab\xe2\x80\xa8\n",
        Op::Del("a"),
        b"y id:ab\xe2\x80\xa8\n",
    ),
    (
        "del keeps a break at the end after a stamp-like word",
        b"2026-01-01 w x +p\xe2\x80\xa8\n",
        Op::Del("w"),
        b"2026-01-01 x +p\xe2\x80\xa8\n",
    ),
    (
        "prepend keeps a break at the end after a stamp-like word",
        b"2026-01-01 x id:ab\xe2\x80\xa8\n",
        Op::Prepend("(C)"),
        b"(C) 2026-01-01 x id:ab\xe2\x80\xa8\n",
    ),
    (
        "prepend puts a tag on a priority alone",
        b"(A) \n",
        Op::Prepend("+q"),
        b"(A) +q\n",
    ),
];

#[test]
fn prepend_and_del_trim_only_spaces_and_tabs() {
    for (name, before, op, after) in NON_UTF8 {
        let dir = folder("", None);
        std::fs::write(&dir.found.todo, before).expect("write");
        let env = dir.env();
        call(&env, "1", op).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = std::fs::read(&dir.found.todo).expect("read");
        assert_eq!(got, after, "{name}");
    }
}

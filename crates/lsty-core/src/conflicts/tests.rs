use super::copies_of;

/// The copies of `file` among `names`, from a table row.
struct Case {
    file: &'static str,
    names: &'static [&'static str],
    copies: &'static [&'static str],
}

const SYNCTHING: &str = "todo.sync-conflict-20241231-235959-ABCDEFG.txt";
const DROPBOX: &str = "todo (Ann's conflicted copy 2024-12-31).txt";
const NEXTCLOUD: &str = "todo (conflicted copy 2024-12-31 235959).txt";
const NEXTCLOUD_USER: &str =
    "todo (conflicted copy Ann 2024-12-31 235959).txt";

const CASES: &[Case] = &[
    Case {
        file: "todo.txt",
        names: &[
            SYNCTHING,
            DROPBOX,
            NEXTCLOUD,
            NEXTCLOUD_USER,
            "todo (Ann's conflicted copy 2024-12-31) (1).txt",
            "todo.txt",
            "done.txt",
        ],
        copies: &[
            "todo (Ann's conflicted copy 2024-12-31) (1).txt",
            DROPBOX,
            NEXTCLOUD,
            NEXTCLOUD_USER,
            SYNCTHING,
        ],
    },
    // another file's copies, and files that are only alike
    Case {
        file: "todo.txt",
        names: &[
            "done.sync-conflict-20241231-235959-ABCDEFG.txt",
            "done (conflicted copy 2024-12-31 235959).txt",
            "todo-work.txt",
            "todo 2.txt",
            "todo (2).txt",
            "todo (copy).txt",
            "todo (conflicted copy).txt",
            "todo (conflicted copy from laptop).txt",
            "todo.txt.bak",
            "todo.sync-conflict-20241231-235959-ABCDEFG.md",
            "todo.sync-conflict-2024-235959-ABCDEFG.txt",
            "todo.sync-conflict-20241231-235959.txt",
            "todo.sync-conflict-20241231-235959-AB-CD.txt",
            "todo.sync-conflict-.txt",
            "xtodo.sync-conflict-20241231-235959-ABCDEFG.txt",
            ".todo.txt.lock",
            ".todo.txt.lsty-123.tmp",
            "OneDrive todo-DESKTOP.txt",
            "todo (Ann's conflicted copy 2024-12-31",
        ],
        copies: &[],
    },
    Case {
        file: "done.txt",
        names: &[
            "done.sync-conflict-20241231-235959-ABCDEFG.txt",
            "done (conflicted copy 2024-12-31 235959).txt",
            SYNCTHING,
        ],
        copies: &[
            "done (conflicted copy 2024-12-31 235959).txt",
            "done.sync-conflict-20241231-235959-ABCDEFG.txt",
        ],
    },
    // a custom name, and one without an extension
    Case {
        file: "work.txt",
        names: &[
            "work.sync-conflict-20241231-235959-ABCDEFG.txt",
            "work (conflicted copy 2024-12-31 235959).txt",
            "work.txt",
            SYNCTHING,
        ],
        copies: &[
            "work (conflicted copy 2024-12-31 235959).txt",
            "work.sync-conflict-20241231-235959-ABCDEFG.txt",
        ],
    },
    Case {
        file: "todo",
        names: &[
            "todo.sync-conflict-20241231-235959-ABCDEFG",
            "todo (conflicted copy 2024-12-31 235959)",
            SYNCTHING,
        ],
        copies: &[
            "todo (conflicted copy 2024-12-31 235959)",
            "todo.sync-conflict-20241231-235959-ABCDEFG",
        ],
    },
    Case {
        file: "todo.tar.gz",
        names: &["todo.tar.sync-conflict-20241231-235959-ABCDEFG.gz"],
        copies: &["todo.tar.sync-conflict-20241231-235959-ABCDEFG.gz"],
    },
];

#[test]
fn names_that_are_conflict_copies() {
    for case in CASES {
        let got = copies_of(case.file, case.names.iter().copied());
        assert_eq!(got, case.copies, "copies of {}", case.file);
    }
}

/// A todo file whose name is not UTF-8 still finds its copies. Not on
/// macOS, whose volumes refuse such a name.
#[test]
#[cfg(target_os = "linux")]
fn a_name_that_is_not_text_finds_its_copies() {
    use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt as _};

    use crate::discover::{FileState, Found, FoundBy};

    let dir = tempfile::tempdir().unwrap();
    let name = |tail: &[u8]| [b"t\xffdo".as_slice(), tail].concat();
    let todo = dir.path().join(OsStr::from_bytes(&name(b".txt")));
    let copy = name(b".sync-conflict-20241231-235959-ABCDEFG.txt");
    for file in [&todo, &dir.path().join(OsStr::from_bytes(&copy))] {
        fs::write(file, "").unwrap();
    }
    let found = Found {
        done: dir.path().join("done.txt"),
        todo,
        report_file: None,
        found_by: FoundBy::File,
        state: FileState::Exists,
    };
    let said: Vec<_> = super::warnings(&found)
        .into_iter()
        .map(|w| w.message())
        .collect();
    let want =
        format!("sync conflict copy {}", String::from_utf8_lossy(&copy));
    assert_eq!(said, [want]);
}

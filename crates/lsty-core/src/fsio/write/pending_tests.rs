use std::{
    ffi::OsStr,
    fs, io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::symlink,
    },
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use super::{
    pending::{
        Entry, Pending, Settled, finish_pending, parse_stamp, pending_name,
        put_stamp,
    },
    temp_name, write_all,
    write_tests::{
        crash_at, crash_at_nth, old_files, planned, texts, write_new,
    },
};
use crate::{
    errs,
    errs::{Code, Settle},
    fsio::{
        Hooks, OsHooks, Stamp, clean_orphans, is_crash, read,
        test_util::{dir, put, temps, text},
    },
};

/// `finish_pending` of a list whose files are `paths`, the todo file first.
fn finish(
    paths: &[PathBuf],
    hooks: &dyn Hooks,
) -> errs::Result<Option<Settled>> {
    let others: Vec<&Path> = paths[1..].iter().map(PathBuf::as_path).collect();
    finish_pending(&paths[0], &others, hooks)
}

/// The field of `stamp`, without its NUL.
fn stamp_text(stamp: Option<Stamp>) -> Vec<u8> {
    let mut out = Vec::new();
    put_stamp(&mut out, stamp);
    out.pop();
    out
}

/// Whether the record of the todo file `todo` is there, a file.
fn recorded(todo: &Path) -> bool {
    let record = todo.with_file_name(pending_name(todo));
    fs::symlink_metadata(record).is_ok_and(|m| m.is_file())
}

fn pending_file(d: &Path) -> String {
    pending_name(&d.join("todo.txt"))
        .to_string_lossy()
        .into_owned()
}

/// What a write of `count` files that stops at `point` after `skip` calls
/// leaves: the files that were renamed, the temps and the record.
type Stop = (&'static str, usize, usize, bool);

const STOPS: [Stop; 10] = [
    ("temp sync", 0, 0, false),
    ("temp sync", 1, 0, false),
    // the record's sync, of two files
    ("temp sync", 2, 0, false),
    ("before rename", 0, 0, true),
    ("after rename", 0, 1, true),
    ("after folder sync", 0, 1, true),
    ("before rename", 1, 1, true),
    ("after rename", 1, 2, true),
    ("after folder sync", 1, 2, true),
    ("after folder sync", 2, 3, true),
];

/// A one-file write has no record, and a stop at a call it does not make
/// is not a stop.
#[test]
fn a_stop_leaves_the_temps_and_the_record_of_the_rest() {
    for count in [1, 2, 3] {
        for (point, skip, renamed, record) in STOPS {
            let calls = count + usize::from(count > 1 && point == "temp sync");
            if skip >= calls {
                continue;
            }
            let (_tmp, d) = dir();
            let paths = old_files(&d, count);
            let err =
                write_new(&paths, &crash_at_nth(point, skip)).unwrap_err();
            assert!(is_crash(&err), "{point} {skip}");
            let mut want: Vec<_> = paths
                .iter()
                .skip(renamed)
                .map(|p| {
                    temp_name(p.file_name().unwrap())
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            if !record {
                want.clear();
            } else if count > 1 {
                want.push(pending_file(&d));
            }
            want.sort();
            assert_eq!(temps(&d), want, "{count} files, {point} {skip}");
            let news: Vec<_> = (0..count)
                .map(|i| if i < renamed { "new" } else { "old" })
                .collect();
            assert_eq!(texts(&paths), news, "{count} files, {point} {skip}");
        }
    }
}

#[test]
fn a_rename_that_fails_removes_all_at_the_first_file_and_keeps_the_rest_after()
{
    let (_tmp, d) = dir();
    let paths = old_files(&d, 2);
    // A folder at the second name fails the second rename.
    fs::remove_file(&paths[1]).unwrap();
    fs::create_dir(&paths[1]).unwrap();
    let err = write_new(&paths, &OsHooks).unwrap_err();
    assert_eq!(err.code(), Code::Io);
    assert_eq!(text(&paths[0]), "new");
    let mut want = vec![
        temp_name(paths[1].file_name().unwrap())
            .to_string_lossy()
            .into_owned(),
        pending_file(&d),
    ];
    want.sort();
    assert_eq!(temps(&d), want);
    // A folder at the first name fails the first: nothing is left.
    let (_tmp, d) = dir();
    let paths = old_files(&d, 2);
    fs::remove_file(&paths[0]).unwrap();
    fs::create_dir(&paths[0]).unwrap();
    write_new(&paths, &OsHooks).unwrap_err();
    assert_eq!(text(&paths[1]), "old");
    assert_eq!(temps(&d), Vec::<String>::new());
}

/// A write of `count` files that stopped at `point` after `skip` calls.
fn stopped(
    d: &Path,
    count: usize,
    point: &'static str,
    skip: usize,
) -> Vec<PathBuf> {
    let paths = old_files(d, count);
    write_new(&paths, &crash_at_nth(point, skip)).unwrap_err();
    paths
}

/// The temp of `path`, as the process that stopped named it.
fn temp_of(path: &Path) -> PathBuf {
    path.with_file_name(temp_name(path.file_name().unwrap()))
}

/// What a finish says, by the places of the files in the write.
enum Said {
    Nothing,
    Finished(&'static [usize]),
    Changed(&'static [usize]),
}

struct Finish {
    name: &'static str,
    count: usize,
    point: &'static str,
    skip: usize,
    edit: fn(&[PathBuf]),
    said: Said,
    texts: &'static [&'static str],
}

impl Said {
    fn settled(&self, paths: &[PathBuf]) -> Option<Settled> {
        match *self {
            Self::Nothing => None,
            Self::Finished(at) => {
                Some(Settled(Settle::Finished, pick(paths, at)))
            }
            Self::Changed(at) => {
                Some(Settled(Settle::Changed, pick(paths, at)))
            }
        }
    }
}

const EDITED: &str = "edited by hand";

/// Sets the time of the last change of `path`.
fn set_time(path: &Path, time: SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

/// Writes `text` over `path` in place, as an editor does, and moves the
/// time of the file on by `later`, so a text as long as the old one is told
/// by its time.
fn edit(path: &Path, text: &str, later: Duration) {
    let was = fs::metadata(path).unwrap().modified().unwrap();
    fs::write(path, text).unwrap();
    set_time(path, was + later);
}

const SECONDS: Duration = Duration::from_secs(2);
const NANOSECOND: Duration = Duration::from_nanos(1);

/// Replaces `path` with a file of the same bytes, the same time and another
/// inode.
fn replace_alike(path: &Path) {
    let was = fs::metadata(path).unwrap().modified().unwrap();
    let side = path.with_extension("side");
    fs::copy(path, &side).unwrap();
    set_time(&side, was);
    fs::rename(&side, path).unwrap();
}

const FINISHES: [Finish; 10] = [
    Finish {
        name: "all renamed",
        count: 2,
        point: "after folder sync",
        skip: 1,
        edit: |_| {},
        said: Said::Nothing,
        texts: &["new", "new"],
    },
    Finish {
        name: "none renamed",
        count: 2,
        point: "before rename",
        skip: 0,
        edit: |_| {},
        said: Said::Nothing,
        texts: &["old", "old"],
    },
    Finish {
        name: "a prefix renamed",
        count: 3,
        point: "after folder sync",
        skip: 0,
        edit: |_| {},
        said: Said::Finished(&[1, 2]),
        texts: &["new", "new", "new"],
    },
    Finish {
        name: "a renamed file edited",
        count: 3,
        point: "after folder sync",
        skip: 0,
        edit: |p| edit(&p[0], "NEW", SECONDS),
        said: Said::Changed(&[0]),
        texts: &["NEW", "old", "old"],
    },
    Finish {
        name: "an unrenamed target edited",
        count: 3,
        point: "after folder sync",
        skip: 0,
        edit: |p| edit(&p[2], "OLD", NANOSECOND),
        said: Said::Changed(&[2]),
        texts: &["new", "old", "OLD"],
    },
    Finish {
        name: "an unrenamed target replaced by a file alike",
        count: 2,
        point: "after folder sync",
        skip: 0,
        edit: |p| replace_alike(&p[1]),
        said: Said::Changed(&[1]),
        texts: &["new", "old"],
    },
    Finish {
        name: "an unrenamed target emptied",
        count: 2,
        point: "after folder sync",
        skip: 0,
        edit: |p| put(&p[1], "", 0o644),
        said: Said::Changed(&[1]),
        texts: &["new", ""],
    },
    Finish {
        name: "an unrenamed temp edited",
        count: 2,
        point: "after folder sync",
        skip: 0,
        edit: |p| put(&temp_of(&p[1]), EDITED, 0o644),
        said: Said::Changed(&[1]),
        texts: &["new", "old"],
    },
    Finish {
        name: "none renamed and a later temp gone",
        count: 3,
        point: "before rename",
        skip: 0,
        edit: |p| fs::remove_file(temp_of(&p[1])).unwrap(),
        said: Said::Nothing,
        texts: &["old", "old", "old"],
    },
    Finish {
        name: "an unrenamed target removed",
        count: 3,
        point: "after folder sync",
        skip: 1,
        edit: |p| fs::remove_file(&p[2]).unwrap(),
        said: Said::Changed(&[2]),
        texts: &["new", "new", "<gone>"],
    },
];

#[test]
fn finishing_a_stopped_write() {
    for row in FINISHES {
        let (_tmp, d) = dir();
        let paths = stopped(&d, row.count, row.point, row.skip);
        (row.edit)(&paths);
        let want = row.said.settled(&paths);
        let got = finish(&paths, &OsHooks).unwrap();
        assert_eq!(got, want, "{}", row.name);
        assert!(!recorded(&paths[0]), "{}", row.name);
        if matches!(row.said, Said::Changed(_)) {
            assert_eq!(temps(&d), Vec::<String>::new(), "{}", row.name);
        }
        let got: Vec<_> = paths
            .iter()
            .map(|p| fs::read_to_string(p).unwrap_or_else(|_| "<gone>".into()))
            .collect();
        assert_eq!(got, row.texts, "{}", row.name);
        for p in &paths {
            clean_orphans(p).unwrap();
        }
        assert_eq!(temps(&d), Vec::<String>::new(), "{}", row.name);
    }
}

fn pick(paths: &[PathBuf], at: &[usize]) -> Vec<PathBuf> {
    at.iter().map(|&i| paths[i].clone()).collect()
}

/// How a part of the record is made wrong.
#[derive(Clone, Copy, Debug)]
enum Wrong {
    NotANumber,
    Empty,
    OneTooMany,
    OneTooFew,
    JoinedToTheNext,
}

impl Wrong {
    const ALL: [Self; 5] = [
        Self::NotANumber,
        Self::Empty,
        Self::OneTooMany,
        Self::OneTooFew,
        Self::JoinedToTheNext,
    ];

    fn apply(self, parts: &mut Vec<Vec<u8>>, i: usize) {
        match self {
            Self::NotANumber => parts[i] = b"x".to_vec(),
            Self::Empty => parts[i].clear(),
            Self::OneTooMany => parts.insert(i + 1, parts[i].clone()),
            Self::OneTooFew => drop(parts.remove(i)),
            Self::JoinedToTheNext => {
                let next = parts.remove(i + 1);
                parts[i].extend(next);
            }
        }
    }
}

/// Where a part is, in the fields of the record of a write of two files
/// stopped after the first rename, which would finish: the tag, the four of
/// the first file and the four of the second (target, temp, read stamp,
/// temp stamp), then the empty one after the last NUL.
#[derive(Clone, Copy, Debug)]
enum Part {
    /// A field, by its separator after it.
    Field(usize),
    /// A number of the stamp in a field, by its separator after it.
    Number(usize, usize),
    /// A part of the temp's name in a field: the dot, the target's name,
    /// `.lsty-`, the number, `.tmp`. It has no separator.
    Temp(usize, usize),
}

type Edit = Box<dyn Fn(&Path, &mut Vec<Vec<u8>>)>;

/// Every part of the record made wrong in every way that has a meaning
/// there, one at a time, then the whole records.
fn garbage() -> Vec<(String, Edit)> {
    let fields = (0..9).map(Part::Field);
    let numbers = [3, 4, 7, 8]
        .into_iter()
        .flat_map(|f| (0..5).map(move |n| Part::Number(f, n)));
    let mut rows: Vec<_> = fields
        .chain(numbers)
        .flat_map(|p| Wrong::ALL.map(|w| (p, w)))
        .filter(|row| {
            !matches!(row, (Part::Number(_, 4), Wrong::JoinedToTheNext))
        })
        .collect();
    for f in [2, 6] {
        for n in 0..5 {
            for w in [Wrong::NotANumber, Wrong::Empty] {
                rows.push((Part::Temp(f, n), w));
            }
        }
    }
    let rows = rows.into_iter().map(|row| {
        let edit: Edit = Box::new(move |d, f| spoil(d, f, row));
        (format!("{row:?}"), edit)
    });
    // The records that are not one part wrong.
    let whole: [(&str, Edit); 3] = [
        ("a target of no list", Box::new(|d, f| foreign(d, f))),
        ("empty", Box::new(|_, f| f.clear())),
        (
            "the tag alone",
            Box::new(|_, f| *f = vec![f[0].clone(), vec![]]),
        ),
    ];
    rows.chain(whole.map(|(name, edit)| (name.to_owned(), edit)))
        .collect()
}

fn spoil(d: &Path, f: &mut Vec<Vec<u8>>, (part, wrong): (Part, Wrong)) {
    match part {
        Part::Field(i) => wrong.apply(f, i),
        Part::Number(at, i) => {
            let mut parts: Vec<_> =
                f[at].split(|&b| b == b':').map(<[u8]>::to_vec).collect();
            wrong.apply(&mut parts, i);
            f[at] = parts.join(&b':');
        }
        Part::Temp(at, i) => {
            let base = Path::new(OsStr::from_bytes(&f[at - 1]));
            let base = base.file_name().unwrap().as_bytes();
            let digits = &f[at][base.len() + 7..f[at].len() - 4];
            let mut parts = [".".as_bytes(), base, b".lsty-", digits, b".tmp"]
                .map(<[u8]>::to_vec)
                .to_vec();
            wrong.apply(&mut parts, i);
            retemp(d, f, at, &parts.concat());
        }
    }
}

/// Renames the temp in field `at` to `name`, in the record and, when it is
/// there, in the folder.
fn retemp(d: &Path, f: &mut [Vec<u8>], at: usize, name: &[u8]) {
    let from = d.join(OsStr::from_bytes(&f[at]));
    if from.exists() {
        fs::rename(from, d.join(OsStr::from_bytes(name))).unwrap();
    }
    f[at] = name.to_vec();
}

/// Makes the second target `<d>/other.txt`, a file of no list, with the
/// temp of the write renamed to a temp of it and its read stamp that of the
/// file, so all but its place in the list proves.
fn foreign(d: &Path, f: &mut [Vec<u8>]) {
    let target = d.join("other.txt");
    put(&target, "other", 0o644);
    let temp = ".other.txt.lsty-1.tmp";
    fs::rename(d.join(OsStr::from_bytes(&f[6])), d.join(temp)).unwrap();
    f[7] = stamp_text(read(&target).unwrap().stamp);
    f[5] = target.into_os_string().into_vec();
    f[6] = temp.into();
}

#[test]
fn a_record_that_does_not_parse_is_dropped_unsaid() {
    for (name, edit) in garbage() {
        let (_tmp, d) = dir();
        let paths = stopped(&d, 2, "after folder sync", 0);
        let record = d.join(pending_file(&d));
        let mut fields: Vec<_> = fs::read(&record)
            .unwrap()
            .split(|&b| b == 0)
            .map(<[u8]>::to_vec)
            .collect();
        edit(&d, &mut fields);
        fs::write(&record, fields.join(&0)).unwrap();
        let mut left = temps(&d);
        left.retain(|t| *t != pending_file(&d));
        assert_eq!(finish(&paths, &OsHooks).unwrap(), None, "{name}");
        assert!(!recorded(&paths[0]), "{name}");
        assert_eq!(texts(&paths), ["new", "old"], "{name}");
        assert_eq!(temps(&d), left, "{name}: nothing else touched");
    }
}

#[test]
fn a_record_whose_folder_is_gone_says_it_changed() {
    let (_tmp, d) = dir();
    fs::create_dir(d.join("sub")).unwrap();
    let paths = [d.join("todo.txt"), d.join("sub/done.txt")];
    for p in &paths {
        put(p, "old", 0o644);
    }
    write_new(&paths, &crash_at("after folder sync")).unwrap_err();
    fs::remove_dir_all(d.join("sub")).unwrap();
    // The first file is as the stop left it, the second proves nothing.
    let got = finish(&paths, &OsHooks).unwrap();
    assert_eq!(got, Some(Settled(Settle::Changed, pick(&paths, &[1]))));
    assert!(!recorded(&paths[0]));
    assert_eq!(text(&paths[0]), "new");
    assert_eq!(finish(&paths, &OsHooks).unwrap(), None);
}

/// A folder or a link (even to a file) at the record's name: a write goes
/// on without a record, and the scan reads it as none and leaves it. A
/// finish reads a link to a list's file as a record that does not parse.
#[test]
fn a_non_file_at_the_record_name_is_no_record() {
    type NonFile = (
        &'static str,
        fn(&Path, &Path) -> io::Result<()>,
        fn(&Path) -> bool,
    );
    let rows: [NonFile; 2] = [
        ("folder", |r, _| fs::create_dir(r), Path::is_dir),
        ("link", |r, to| symlink(to, r), Path::is_symlink),
    ];
    for (name, make, kept) in rows {
        let (_tmp, d) = dir();
        fs::create_dir(d.join("sub")).unwrap();
        let paths = [d.join("todo.txt"), d.join("sub/done.txt")];
        let record = d.join(pending_file(&d));
        make(&record, &paths[0]).unwrap();
        put(&paths[0], "old", 0o644);
        assert!(!clean_orphans(&paths[0]).unwrap(), "{name}");
        write_new(&paths, &OsHooks).unwrap();
        assert_eq!(texts(&paths), ["new", "new"], "{name}");
        assert!(kept(&record), "{name}");
        assert_eq!(finish(&paths, &OsHooks).unwrap(), None, "{name}");
    }
}

#[test]
fn a_name_that_cannot_be_looked_at_proves_nothing() {
    let (_tmp, d) = dir();
    let paths = old_files(&d, 1);
    // The temp of this name is too long for the system.
    let long = d.join("x".repeat(250));
    let stamp = read(&paths[0]).unwrap().stamp.unwrap();
    let temp = temp_name(long.file_name().unwrap());
    let entry = |target: &Path, temp: &OsStr| Entry {
        target: target.to_owned(),
        temp: temp.to_owned(),
        read: None,
        temp_stamp: stamp,
    };
    let entries = vec![
        entry(&paths[0], &temp_name(paths[0].file_name().unwrap())),
        entry(&long, &temp),
    ];
    fs::write(d.join(pending_file(&d)), Pending { entries }.bytes()).unwrap();
    let got = finish(&[paths[0].clone(), long.clone()], &OsHooks).unwrap();
    assert_eq!(got, Some(Settled(Settle::Changed, vec![long])));
}

#[test]
fn files_that_were_not_there_are_finished_and_a_file_made_since_is_not() {
    for made in [false, true] {
        let (_tmp, d) = dir();
        let paths = [d.join("todo.txt"), d.join("done.txt")];
        let new = |p| planned(p, b"new");
        let files = [new(&paths[0]), new(&paths[1])];
        let hooks = crash_at("after folder sync");
        write_all(&paths[0], &files, &hooks).unwrap_err();
        if made {
            put(&paths[1], EDITED, 0o644);
        }
        let got = finish(&paths, &OsHooks).unwrap();
        let (want, second) = if made {
            (Settled(Settle::Changed, pick(&paths, &[1])), EDITED)
        } else {
            (Settled(Settle::Finished, pick(&paths, &[1])), "new")
        };
        assert_eq!(got, Some(want), "{made}");
        assert_eq!(texts(&paths), ["new", second], "{made}");
    }
}

#[test]
fn no_record_finishes_nothing() {
    let (_tmp, d) = dir();
    let paths = old_files(&d, 2);
    assert!(!recorded(&paths[0]));
    assert_eq!(finish(&paths, &OsHooks).unwrap(), None);
}

#[test]
fn a_stop_inside_a_finish_is_finished_by_the_next() {
    let (_tmp, d) = dir();
    let paths = stopped(&d, 3, "after folder sync", 0);
    let err = finish(&paths, &crash_at("after rename")).unwrap_err();
    assert!(is_crash(&err));
    assert_eq!(texts(&paths), ["new", "new", "old"]);
    assert!(recorded(&paths[0]));
    let got = finish(&paths, &OsHooks).unwrap();
    assert_eq!(got, Some(Settled(Settle::Finished, pick(&paths, &[2]))));
    assert_eq!(texts(&paths), ["new", "new", "new"]);
    assert_eq!(temps(&d), Vec::<String>::new());
}

#[test]
fn a_stamp_keeps_an_inode_above_i64_whole() {
    let at = |ino| Stamp {
        dev: 1,
        ino,
        len: 2,
        secs: 3,
        nanos: 4,
    };
    let (low, high) = (at(u64::MAX - 1), at(u64::MAX));
    assert_eq!(parse_stamp(&stamp_text(Some(high))), Some(high));
    assert_ne!(low, high);
}

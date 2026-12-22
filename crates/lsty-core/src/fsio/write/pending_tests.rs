use std::{
    cell::RefCell,
    collections::BTreeSet,
    ffi::OsStr,
    fs::{self, File},
    io, iter,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, symlink},
    },
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use rustix::io::Errno;

use super::{
    Halted, base_name_text,
    pending::{
        Entry, Look, Pending, Settled, finish_looking, parse_stamp,
        pending_name, put_stamp,
    },
    temp_name, write_all,
    write_tests::{
        crash_at, crash_at_nth, old_files, planned, texts, write_new,
    },
};
use crate::{
    errs,
    errs::{Clause, Code, Field, Lsty, Msg, Settle, lossy_path},
    fsio::{
        Hooks, OsHooks, Stamp, clean_orphans, is_crash, read,
        read::MAX_LEN,
        test_util::{dir, put, temps, text},
    },
};

type Got = errs::Result<Option<Settled>>;

/// `finish_pending` of a list whose files are `paths`, the todo file first.
fn finish(paths: &[PathBuf], hooks: &dyn Hooks) -> Got {
    finish_with(paths, hooks, &|_| Ok(()))
}

/// [`finish`] with `look` before each look.
fn finish_with(paths: &[PathBuf], hooks: &dyn Hooks, look: Look<'_>) -> Got {
    let others: Vec<&Path> = paths[1..].iter().map(PathBuf::as_path).collect();
    finish_looking(&paths[0], &others, hooks, look)
}

/// Hooks that write down each folder sync and rename, and fail the sync
/// `fault` counts to.
struct Steps {
    /// The folder `sub`, when there is one.
    sub: Option<u64>,
    fault: Option<(usize, Errno)>,
    calls: RefCell<Vec<String>>,
}

impl Steps {
    fn new(d: &Path, fault: Option<(usize, Errno)>) -> Self {
        Self {
            sub: fs::metadata(d.join("sub")).ok().map(|m| m.ino()),
            fault,
            calls: RefCell::default(),
        }
    }
}

impl Hooks for Steps {
    fn before_rename(&self, target: &Path) -> io::Result<()> {
        let call = format!("rename {}", base_name_text(target));
        self.calls.borrow_mut().push(call);
        Ok(())
    }

    fn sync_dir(&self, dir: &File) -> io::Result<()> {
        let sub = Some(dir.metadata()?.ino()) == self.sub;
        let mut calls = self.calls.borrow_mut();
        let nth = calls.iter().filter(|c| c.starts_with("sync")).count();
        calls.push(if sub { "sync sub" } else { "sync ." }.into());
        match self.fault {
            Some((at, errno)) if at == nth => Err(errno.into()),
            _ => Ok(()),
        }
    }
}

fn steps(calls: &[&str]) -> Vec<String> {
    calls.iter().map(ToString::to_string).collect()
}

/// The looks of a finish of three files in one folder: the record, the
/// folder of each file, then the two names of each.
const LOOKS: usize = 10;

/// [`finish`] with `act` before the look `nth`, and the paths looked at.
fn finish_at_look(
    paths: &[PathBuf],
    nth: usize,
    act: &dyn Fn() -> io::Result<()>,
) -> (Vec<PathBuf>, Got) {
    let looks = RefCell::new(Vec::new());
    let got = finish_with(paths, &OsHooks, &|at| {
        looks.borrow_mut().push(at.to_owned());
        let now = looks.borrow().len() == nth + 1;
        if now { act() } else { Ok(()) }
    });
    (looks.into_inner(), got)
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

/// What the error of a write of `paths` that stopped after `renamed` of
/// them says: which were written, as a field too, and that the next write
/// finishes it, only when some and not all were, and the record is there.
/// Then every file stands, else those renamed.
fn stop_says(
    halted: &Halted,
    paths: &[PathBuf],
    renamed: usize,
    record: bool,
) {
    let err = &halted.error;
    let names = |ps: &[PathBuf]| -> Vec<String> {
        ps.iter().map(|p| base_name_text(p)).collect()
    };
    let some = 0 < renamed && renamed < paths.len();
    let first = err.said().clauses().first();
    let (written, left) = paths.split_at(renamed);
    let clause = Clause::Stopped(names(written), names(left));
    assert_eq!(first == Some(&clause), some, "{err}");
    let field = Field::Strs(written.iter().map(lossy_path).collect());
    assert_eq!(err.field("written"), some.then_some(&field), "{err}");
    let hint = err.hint(&Lsty::CLI);
    let want = (some && record).then_some("the next write finishes it");
    assert_eq!(hint.as_deref(), want, "{err}");
    let stands = if want.is_some() { paths.len() } else { renamed };
    assert_eq!(halted.stands, stands, "{err}");
}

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
            assert!(is_crash(&err.error), "{point} {skip}");
            stop_says(&err, &paths, renamed, record);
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
    let err = write_new(&paths, &OsHooks).unwrap_err().error;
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
    stopped_in(d, (count, false), point, skip)
}

/// [`stopped`], with the second file in the folder `sub` when `apart`.
fn stopped_in(
    d: &Path,
    (count, apart): (usize, bool),
    point: &'static str,
    skip: usize,
) -> Vec<PathBuf> {
    let mut paths = old_files(d, count);
    if apart {
        fs::create_dir(d.join("sub")).unwrap();
        let to = d.join("sub/done.txt");
        fs::rename(&paths[1], &to).unwrap();
        paths[1] = to;
    }
    write_new(&paths, &crash_at_nth(point, skip)).unwrap_err();
    paths
}

/// The temps and records in the folders of `paths`.
fn all_temps(paths: &[PathBuf]) -> Vec<String> {
    let folders: BTreeSet<_> = paths.iter().map(|p| p.parent()).collect();
    folders.iter().flat_map(|d| temps(d.unwrap())).collect()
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
    Failed(&'static [usize]),
}

struct Finish {
    name: &'static str,
    count: usize,
    /// Whether the second file is in another folder, `sub`.
    apart: bool,
    point: &'static str,
    skip: usize,
    edit: fn(&[PathBuf]),
    /// The folder sync of the finish that fails for good.
    fault: Option<usize>,
    said: Said,
    /// The folder syncs and the renames of the finish.
    steps: &'static [&'static str],
    texts: &'static [&'static str],
}

/// Two files in a folder, stopped after the first is renamed and synced.
const FINISH: Finish = Finish {
    name: "",
    count: 2,
    apart: false,
    point: "after folder sync",
    skip: 0,
    edit: |_| {},
    fault: None,
    said: Said::Nothing,
    steps: &["sync ."],
    texts: &["new", "old"],
};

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
            Self::Failed(at) => Some(Settled(Settle::Failed, pick(paths, at))),
        }
    }
}

const EDITED: &str = "edited by hand";

/// Sets the time of the last write of `path`, again until its status time
/// is a new one: the system's clock for it moves in steps.
fn set_time(path: &Path, time: SystemTime) {
    let file = File::options().write(true).open(path).unwrap();
    let status = || {
        let now = file.metadata().unwrap();
        (now.ctime(), now.ctime_nsec())
    };
    let was = status();
    while status() == was {
        file.set_modified(time).unwrap();
    }
}

/// Writes `text` over `path` in place, as an editor does, and moves the
/// time of the file on by `later`, so a text as long as the old one is told
/// by its time; by none, only its status time tells.
fn edit(path: &Path, text: &str, later: Duration) {
    let was = fs::metadata(path).unwrap().modified().unwrap();
    fs::write(path, text).unwrap();
    set_time(path, was + later);
}

const SECONDS: Duration = Duration::from_secs(2);
const NANOSECOND: Duration = Duration::from_nanos(1);

fn remove_temp(path: &Path) {
    fs::remove_file(temp_of(path)).unwrap();
}

/// Replaces `path` with a file of the same bytes, the same time and another
/// inode.
fn replace_alike(path: &Path) {
    let was = fs::metadata(path).unwrap().modified().unwrap();
    let side = path.with_extension("side");
    fs::copy(path, &side).unwrap();
    set_time(&side, was);
    fs::rename(&side, path).unwrap();
}

const FINISHES: [Finish; 23] = [
    Finish {
        name: "all renamed",
        skip: 1,
        steps: &["sync .", "sync ."],
        texts: &["new", "new"],
        ..FINISH
    },
    Finish {
        name: "none renamed",
        point: "before rename",
        steps: &[],
        texts: &["old", "old"],
        ..FINISH
    },
    Finish {
        name: "a prefix renamed, which set a new status time",
        count: 3,
        edit: |p| edit(&p[0], "new", Duration::ZERO),
        said: Said::Finished(&[1, 2]),
        steps: &[
            "sync .",
            "rename done.txt",
            "sync .",
            "rename more.txt",
            "sync .",
        ],
        texts: &["new", "new", "new"],
        ..FINISH
    },
    Finish {
        name: "two renamed files edited",
        count: 3,
        skip: 1,
        edit: |p| {
            edit(&p[0], "NEW", SECONDS);
            edit(&p[1], "NEW", NANOSECOND);
        },
        said: Said::Changed(&[0, 1]),
        steps: &["sync .", "sync ."],
        texts: &["NEW", "NEW", "old"],
        ..FINISH
    },
    Finish {
        name: "an unrenamed target edited and its time set back",
        count: 3,
        edit: |p| edit(&p[2], "OLD", Duration::ZERO),
        said: Said::Changed(&[2]),
        texts: &["new", "old", "OLD"],
        ..FINISH
    },
    Finish {
        name: "an unrenamed target replaced by a file alike",
        edit: |p| replace_alike(&p[1]),
        said: Said::Changed(&[1]),
        ..FINISH
    },
    Finish {
        name: "an unrenamed target emptied",
        edit: |p| put(&p[1], "", 0o644),
        said: Said::Changed(&[1]),
        texts: &["new", ""],
        ..FINISH
    },
    Finish {
        name: "an unrenamed temp edited",
        edit: |p| put(&temp_of(&p[1]), EDITED, 0o644),
        said: Said::Changed(&[1]),
        ..FINISH
    },
    Finish {
        name: "none renamed and a later temp gone",
        count: 3,
        point: "before rename",
        edit: |p| remove_temp(&p[1]),
        steps: &[],
        texts: &["old", "old", "old"],
        ..FINISH
    },
    Finish {
        name: "an unrenamed target removed",
        count: 3,
        skip: 1,
        edit: |p| fs::remove_file(&p[2]).unwrap(),
        said: Said::Changed(&[2]),
        steps: &["sync .", "sync ."],
        texts: &["new", "new", "<gone>"],
        ..FINISH
    },
    Finish {
        name: "all renamed and the last edited",
        skip: 1,
        edit: |p| edit(&p[1], EDITED, SECONDS),
        steps: &["sync .", "sync ."],
        texts: &["new", EDITED],
        ..FINISH
    },
    Finish {
        name: "none renamed, a later temp gone and its target edited",
        point: "before rename",
        edit: |p| {
            remove_temp(&p[1]);
            edit(&p[1], EDITED, SECONDS);
        },
        texts: &["old", EDITED],
        ..FINISH
    },
    Finish {
        name: "the last temp gone",
        edit: |p| remove_temp(&p[1]),
        said: Said::Failed(&[1]),
        ..FINISH
    },
    Finish {
        name: "a middle temp gone",
        count: 3,
        edit: |p| remove_temp(&p[1]),
        said: Said::Failed(&[1, 2]),
        texts: &["new", "old", "old"],
        ..FINISH
    },
    Finish {
        name: "a middle temp gone and the last target edited",
        count: 3,
        edit: |p| {
            remove_temp(&p[1]);
            edit(&p[2], EDITED, SECONDS);
        },
        said: Said::Changed(&[2]),
        texts: &["new", "old", EDITED],
        ..FINISH
    },
    Finish {
        name: "the last temp put over its target by hand",
        count: 3,
        edit: |p| fs::rename(temp_of(&p[2]), &p[2]).unwrap(),
        said: Said::Finished(&[1]),
        steps: &["sync .", "sync .", "rename done.txt", "sync ."],
        texts: &["new", "new", "new"],
        ..FINISH
    },
    Finish {
        name: "two folders, stopped before the sync of the first",
        apart: true,
        point: "after rename",
        said: Said::Finished(&[1]),
        steps: &["sync .", "rename done.txt", "sync sub"],
        texts: &["new", "new"],
        ..FINISH
    },
    Finish {
        name: "two folders, stopped before the sync of the second",
        count: 3,
        apart: true,
        point: "after rename",
        skip: 1,
        said: Said::Finished(&[2]),
        steps: &["sync .", "sync sub", "rename more.txt", "sync ."],
        texts: &["new", "new", "new"],
        ..FINISH
    },
    Finish {
        name: "two folders, all renamed",
        apart: true,
        point: "after rename",
        skip: 1,
        steps: &["sync .", "sync sub"],
        texts: &["new", "new"],
        ..FINISH
    },
    Finish {
        name: "a folder that cannot be synced",
        fault: Some(0),
        said: Said::Failed(&[1]),
        ..FINISH
    },
    Finish {
        name: "two folders, the first cannot be synced",
        count: 3,
        apart: true,
        point: "after rename",
        skip: 1,
        fault: Some(0),
        said: Said::Failed(&[2]),
        steps: &["sync .", "sync sub"],
        texts: &["new", "new", "old"],
        ..FINISH
    },
    Finish {
        name: "a folder that cannot be synced and a target edited",
        edit: |p| edit(&p[1], EDITED, SECONDS),
        fault: Some(0),
        said: Said::Changed(&[1]),
        texts: &["new", EDITED],
        ..FINISH
    },
    Finish {
        name: "all renamed, in a folder that cannot be synced",
        skip: 1,
        fault: Some(1),
        steps: &["sync .", "sync ."],
        texts: &["new", "new"],
        ..FINISH
    },
];

#[test]
fn finishing_a_stopped_write() {
    for row in FINISHES {
        let (_tmp, d) = dir();
        let files = (row.count, row.apart);
        let paths = stopped_in(&d, files, row.point, row.skip);
        (row.edit)(&paths);
        let want = (row.said.settled(&paths), steps(row.steps));
        let hooks = Steps::new(&d, row.fault.map(|nth| (nth, Errno::IO)));
        let said = finish(&paths, &hooks).unwrap();
        let got = (said, hooks.calls.into_inner());
        assert_eq!(got, want, "{}", row.name);
        assert!(!recorded(&paths[0]), "{}", row.name);
        if matches!(row.said, Said::Changed(_) | Said::Failed(_)) {
            assert_eq!(
                all_temps(&paths),
                Vec::<String>::new(),
                "{}",
                row.name
            );
        }
        assert_eq!(texts_or_gone(&paths), row.texts, "{}", row.name);
        for p in &paths {
            clean_orphans(p).unwrap();
        }
        assert_eq!(all_temps(&paths), Vec::<String>::new(), "{}", row.name);
    }
}

fn texts_or_gone(paths: &[PathBuf]) -> Vec<String> {
    let text = |p| fs::read_to_string(p).unwrap_or_else(|_| "<gone>".into());
    paths.iter().map(text).collect()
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
    let whole: [(&str, Edit); 5] = [
        ("a target of no list", Box::new(|d, f| foreign(d, f))),
        (
            "the record of a list copied here",
            Box::new(|d, f| copied(d, f, &[(1, "todo.txt"), (5, "done.txt")])),
        ),
        (
            "that of one which shares the done file",
            Box::new(|d, f| copied(d, f, &[(1, "todo.txt")])),
        ),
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

/// Names `files`, each by its field, in another folder, as the record in a
/// copy of a list does.
fn copied(d: &Path, f: &mut [Vec<u8>], files: &[(usize, &str)]) {
    for (at, name) in files {
        f[*at] = d.join("first").join(name).into_os_string().into_vec();
    }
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
        // A whole record of this list is said, but nothing outside the list
        // is touched.
        let said = (name == "a target of no list")
            .then(|| Settled(Settle::Failed, vec![d.join("other.txt")]));
        assert_eq!(finish(&paths, &OsHooks).unwrap(), said, "{name}");
        assert!(!recorded(&paths[0]), "{name}");
        assert_eq!(texts(&paths), ["new", "old"], "{name}");
        assert_eq!(temps(&d), left, "{name}: nothing else touched");
    }
}

#[test]
fn a_temp_another_list_needs_stays_until_that_list_is_written() {
    let (_tmp, d) = dir();
    let paths = stopped(&d, 2, "after folder sync", 0);
    // No record: a file of another name, a link to it and a file too large
    // to read.
    let orphan = ".done.txt.lsty-1.tmp";
    let entries = vec![Entry {
        target: &paths[1],
        temp: orphan.into(),
        read: None,
        temp_stamp: read(&paths[1]).unwrap().stamp.unwrap(),
    }];
    let copy = d.join("copy");
    fs::write(&copy, Pending { entries }.bytes()).unwrap();
    symlink(&copy, d.join(".link.lsty-pending")).unwrap();
    let large = File::create(d.join(".large.lsty-pending")).unwrap();
    large.set_len(MAX_LEN + 1).unwrap();
    let left = temps(&d);
    // done.txt as the list: its own orphan goes, the temp the record of
    // todo.txt names stays.
    put(&d.join(orphan), "", 0o644);
    assert!(!clean_orphans(&paths[1]).unwrap());
    assert_eq!(temps(&d), left);
    edit(&paths[1], "more", Duration::from_secs(5));
    let got = finish(&paths, &OsHooks).unwrap();
    assert_eq!(got, Some(Settled(Settle::Changed, pick(&paths, &[1]))));
    assert_eq!(temps(&d), [".large.lsty-pending", ".link.lsty-pending"]);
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
        // A write that stops after the first file says so, and promises
        // nothing: no record is there for the next write to finish. (The
        // finish above took a link away.)
        if fs::symlink_metadata(&record).is_err() {
            make(&record, &paths[0]).unwrap();
        }
        let hooks = crash_at("after rename");
        let err = write_new(&paths, &hooks).unwrap_err().error;
        let first = err.said().clauses().first();
        let want =
            Clause::Stopped(vec!["todo.txt".into()], vec!["done.txt".into()]);
        assert_eq!(first, Some(&want), "{name}");
        assert_eq!(err.hint(&Lsty::CLI), None, "{name}");
    }
}

#[test]
fn a_name_that_cannot_be_looked_at_proves_nothing() {
    let (_tmp, d) = dir();
    let paths = old_files(&d, 1);
    // The temp of this name is too long for the system.
    let long = d.join("x".repeat(250));
    let stamp = Stamp::of_temp(&rustix::fs::stat(&paths[0]).unwrap());
    let temp = temp_name(long.file_name().unwrap());
    let entry = |target, temp| Entry {
        target,
        temp,
        read: None,
        temp_stamp: stamp,
    };
    let first = temp_name(paths[0].file_name().unwrap());
    let entries = vec![entry(&paths[0], first), entry(&long, temp)];
    fs::write(d.join(pending_file(&d)), Pending { entries }.bytes()).unwrap();
    let got = finish(&[paths[0].clone(), long.clone()], &OsHooks).unwrap();
    assert_eq!(got, Some(Settled(Settle::Changed, vec![long])));
}

/// A look, or after them the sync of the file renamed, that is interrupted,
/// or fails for want of a descriptor or of memory, refuses the write, and
/// the next finishes the stopped one.
#[test]
fn a_look_or_sync_that_fails_for_now_leaves_the_stopped_write_to_the_next() {
    for errno in [Errno::INTR, Errno::MFILE, Errno::NFILE, Errno::NOMEM] {
        for nth in 0..=LOOKS {
            let row = format!("{errno:?} at look {nth}");
            let (_tmp, d) = dir();
            let paths = stopped(&d, 3, "after folder sync", 0);
            let left = temps(&d);
            let (looks, got) = if nth < LOOKS {
                finish_at_look(&paths, nth, &|| Err(errno.into()))
            } else {
                let hooks = Steps::new(&d, Some((0, errno)));
                (vec![d.clone(); nth + 1], finish(&paths, &hooks))
            };
            let err = got.unwrap_err();
            assert_eq!(err.code(), Code::Io, "{row}");
            let at = looks[nth].to_str().unwrap();
            assert!(err.message().contains(at), "{row}: {err}");
            assert_eq!(texts(&paths), ["new", "old", "old"], "{row}");
            assert_eq!(temps(&d), left, "{row}");
            let want = Settled(Settle::Finished, pick(&paths, &[1, 2]));
            let next = finish(&paths, &OsHooks).unwrap();
            assert_eq!(next, Some(want), "{row}");
            assert_eq!(texts(&paths), ["new"; 3], "{row}");
        }
    }
}

/// Any other failure of a look is there to stay: a record that cannot be
/// read is dropped, and a file that cannot be looked at proves nothing.
#[test]
fn a_look_that_fails_for_good_gives_the_stopped_write_up() {
    // The file each look after the record's is at.
    let files = [0, 1, 2, 0, 0, 1, 1, 2, 2];
    let at = iter::once(None).chain(files.map(Some));
    for errno in [Errno::IO, Errno::ACCESS] {
        for (nth, file) in at.clone().enumerate() {
            let row = format!("{errno:?} at look {nth}");
            let (_tmp, d) = dir();
            let paths = stopped(&d, 3, "after folder sync", 0);
            let (_, got) = finish_at_look(&paths, nth, &|| Err(errno.into()));
            let changed = |i| Settled(Settle::Changed, pick(&paths, &[i]));
            assert_eq!(got.unwrap(), file.map(changed), "{row}");
            assert_eq!(texts(&paths), ["new", "old", "old"], "{row}");
            assert!(!recorded(&paths[0]), "{row}");
        }
    }
}

/// The folder of the list is put away at any look and that of another
/// stopped list put in its place: the finish is of the first alone, and the
/// record of the other is there for its own.
#[test]
fn a_finish_leaves_the_record_of_a_list_put_in_its_place() {
    for nth in 0..LOOKS {
        let (_tmp, d) = dir();
        let [list, was, other] = ["list", "was", "other"].map(|n| d.join(n));
        fs::create_dir(&list).unwrap();
        stopped(&list, 3, "after folder sync", 0);
        fs::rename(&list, &other).unwrap();
        fs::create_dir(&list).unwrap();
        let paths = stopped(&list, 3, "after folder sync", 0);
        let swap = || {
            fs::rename(&list, &was)?;
            fs::rename(&other, &list)
        };
        let finished = |texts: [&str; 3]| {
            let settled = Settled(Settle::Finished, pick(&paths, &[1, 2]));
            (Some(settled), texts.map(String::from).to_vec())
        };
        let (looks, got) = finish_at_look(&paths, nth, &swap);
        assert_eq!(looks.len(), LOOKS, "look {nth}");
        let first = (got.unwrap(), texts(&paths));
        assert_eq!(first, finished(["new", "old", "old"]), "look {nth}");
        assert_eq!(temps(&was), Vec::<String>::new(), "look {nth}");
        let then = (finish(&paths, &OsHooks).unwrap(), texts(&paths));
        assert_eq!(then, finished(["new"; 3]), "look {nth}");
    }
}

/// Two files that were not there, stopped after the first rename: absent
/// is as read, so a file whose temp is gone too was not renamed.
#[test]
fn files_that_were_not_there_are_finished_and_a_file_made_since_is_not() {
    type Row = (&'static str, fn(&[PathBuf; 2]), Said, [&'static str; 2]);
    let rows: [Row; 4] = [
        ("as left", |_| {}, Said::Finished(&[1]), ["new", "new"]),
        (
            "made since",
            |p| put(&p[1], EDITED, 0o644),
            Said::Changed(&[1]),
            ["new", EDITED],
        ),
        (
            "its temp gone",
            |p| remove_temp(&p[1]),
            Said::Failed(&[1]),
            ["new", "<gone>"],
        ),
        (
            "the renamed one removed",
            |p| fs::remove_file(&p[0]).unwrap(),
            Said::Nothing,
            ["<gone>", "<gone>"],
        ),
    ];
    for (name, change, said, want) in rows {
        let (_tmp, d) = dir();
        let paths = [d.join("todo.txt"), d.join("done.txt")];
        let new = |p| planned(p, b"new");
        let files = [new(&paths[0]), new(&paths[1])];
        let hooks = crash_at("after folder sync");
        write_all(&paths[0], &files, &hooks).unwrap_err();
        change(&paths);
        let got = finish(&paths, &OsHooks).unwrap();
        assert_eq!(got, said.settled(&paths), "{name}");
        assert_eq!(texts_or_gone(&paths), want, "{name}");
    }
}

#[test]
fn no_record_finishes_nothing() {
    let (_tmp, d) = dir();
    let paths = old_files(&d, 2);
    assert!(!recorded(&paths[0]));
    assert_eq!(finish(&paths, &OsHooks).unwrap(), None);
}

/// A finish that stops says the files it renamed, apart, then names those
/// left in its message, either only when there are some; the next finish
/// says only what it renames itself.
#[test]
fn a_stop_inside_a_finish_is_finished_by_the_next() {
    let both = "did not finish the write that stopped: done.txt, more.txt; ";
    let last = "did not finish the write that stopped: more.txt; ";
    let done = Some("finished the write that stopped: done.txt");
    let all = Some("finished the write that stopped: done.txt, more.txt");
    // Where it stops, at which call, its note, what leads its message, and
    // the files the next finish renames.
    let rows: [(_, _, _, _, &[usize]); 6] = [
        ("before rename", 0, None, both, &[1, 2]),
        ("after rename", 0, done, last, &[2]),
        ("after folder sync", 0, done, last, &[2]),
        ("before rename", 1, done, last, &[2]),
        ("after rename", 1, all, "", &[]),
        ("after folder sync", 1, all, "", &[]),
    ];
    for (point, nth, note, lead, rest) in rows {
        let row = format!("{point} {nth}");
        let (_tmp, d) = dir();
        let paths = stopped(&d, 3, "after folder sync", 0);
        let err = finish(&paths, &crash_at_nth(point, nth)).unwrap_err();
        assert!(is_crash(&err), "{row}");
        assert_eq!(err.note().map(Msg::text).as_deref(), note, "{row}");
        let why = err.said().clauses().last().unwrap().clone();
        let want = format!("{lead}{}", Msg::from(why).text());
        assert_eq!(err.message(), want, "{row}");
        let now =
            [0, 1, 2].map(|i| ["new", "old"][usize::from(rest.contains(&i))]);
        assert_eq!(texts(&paths), now, "{row}");
        assert!(recorded(&paths[0]), "{row}");
        let hooks = Steps::new(&d, None);
        let next = finish(&paths, &hooks).unwrap();
        // It syncs the files renamed before it renames the rest.
        let mut calls = vec!["sync ."; 3 - rest.len()];
        let renames = ["", "rename done.txt", "rename more.txt"];
        calls.extend(rest.iter().flat_map(|&i| [renames[i], "sync ."]));
        let settled = Settled(Settle::Finished, pick(&paths, rest));
        let want = ((!rest.is_empty()).then_some(settled), steps(&calls));
        assert_eq!((next, hooks.calls.into_inner()), want, "{row}");
        assert_eq!(texts(&paths), ["new"; 3], "{row}");
        assert_eq!(temps(&d), Vec::<String>::new(), "{row}");
    }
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

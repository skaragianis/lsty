use std::{fs, os::unix::fs::MetadataExt, time::SystemTime};

use super::{
    Fetched, read,
    read::read_within,
    read_in,
    test_util::{dir, put},
};
use crate::errs::Code;

const RAW: &[u8] = b"\xEF\xBB\xBFone\r\ntwo\r\nlast";

#[test]
fn read_keeps_every_byte() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    fs::write(&path, RAW).unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
    let got = read(&path).unwrap();
    assert_eq!(got.data, RAW);
    let (stamp, is) = (got.stamp.unwrap(), fs::metadata(&path).unwrap());
    assert_eq!((stamp.secs, stamp.nanos), (is.ctime(), is.ctime_nsec()));
}

#[test]
fn read_of_a_missing_file() {
    let (_tmp, d) = dir();
    assert_eq!(read(&d.join("none.txt")).unwrap(), Fetched::default());
}

#[test]
fn read_of_a_folder() {
    let (_tmp, d) = dir();
    let err = read(&d).unwrap_err();
    assert_eq!(err.code(), Code::Io);
    let want = format!("read {}: is a directory", d.display());
    assert_eq!(err.message(), want);
}

#[test]
fn read_of_a_file_over_4_gib_is_refused() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    let file = fs::File::create(&path).unwrap();
    file.set_len(u64::from(u32::MAX) + 1).unwrap();
    let err = read(&path).unwrap_err();
    assert_eq!(err.code(), Code::Io);
    let want = format!("read {}: file too large", path.display());
    assert_eq!(err.message(), want);
}

#[test]
fn a_file_over_the_limit_is_refused_by_its_size_or_by_its_bytes() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    fs::write(&path, "0123456789").unwrap();
    let kept = read_within(&path, 10).unwrap();
    assert_eq!(kept.data, b"0123456789");
    fs::write(&path, "0123456789a").unwrap();
    // The second has no size to refuse it by.
    for file in [path.as_path(), std::path::Path::new("/dev/zero")] {
        let err = read_within(file, 10).unwrap_err();
        let want = format!("read {}: file too large", file.display());
        assert_eq!(err.message(), want);
    }
}

#[test]
fn read_of_an_unreadable_file() {
    let (_tmp, d) = dir();
    let path = d.join("todo.txt");
    put(&path, "x", 0o000);
    if fs::File::open(&path).is_ok() {
        return; // running as root
    }
    let err = read(&path).unwrap_err();
    assert_eq!(err.code(), Code::Io);
    let want = format!("read {}: permission denied", path.display());
    assert_eq!(err.message(), want);
}

#[test]
fn read_through_a_regular_file_is_an_error() {
    let (_tmp, d) = dir();
    put(&d.join("f"), "", 0o644);
    let path = d.join("f").join("todo.txt");
    let err = read(&path).unwrap_err();
    let want = format!("read {}: not a directory", path.display());
    assert_eq!(err.message(), want);
}

#[test]
fn read_in_opens_a_relative_path_from_the_folder_given() {
    let (_tmp, d) = dir();
    fs::write(d.join("keys.toml"), RAW).unwrap();
    let path = std::path::Path::new("keys.toml");
    assert_eq!(read_in(&d, path).unwrap().unwrap(), RAW);
    assert_eq!(
        read_in(std::path::Path::new("/"), &d.join(path))
            .unwrap()
            .unwrap(),
        RAW
    );
}

#[test]
fn read_in_says_none_when_missing_and_words_a_failure() {
    let (_tmp, d) = dir();
    let gone = std::path::Path::new("gone.toml");
    assert_eq!(read_in(&d, gone).unwrap(), None);
    fs::create_dir(d.join("folder")).unwrap();
    let err = read_in(&d, std::path::Path::new("folder")).unwrap_err();
    assert_eq!(err.message(), "read folder: is a directory");
    put(&d.join("f"), "", 0o644);
    let err = read_in(&d, std::path::Path::new("f/keys.toml")).unwrap_err();
    assert_eq!(err.message(), "open f/keys.toml: not a directory");
}

#[test]
fn a_stamp_number_that_does_not_fit_equals_no_real_one() {
    use super::read::fit;
    assert_eq!(fit(7_u64), 7);
    assert_eq!(fit(-7_i32), -7);
    assert_eq!(fit(u64::MAX), -1);
}

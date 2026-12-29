use std::io::Write as _;

use lsty_core::errs::{
    self, Code, Drawn, Error, Field as ErrField, Guard, Lsty, Nr, Ref, SHELL,
    Source,
};

use super::output::{
    Field, Json, error_fields, json_object, write_lines, write_object,
    write_quoted, write_whole,
};

/// The `error` object of `err` as it is written.
fn error_object(mut err: Error) -> String {
    let hint = err.take_hint(&Lsty::CLI);
    hinted_object(&err, hint.as_ref())
}

fn hinted_object(err: &Error, hint: Option<&Drawn>) -> String {
    let error = error_fields(err, hint);
    let mut out = Vec::new();
    write_object(&mut out, "/dev/stdout", &error, |w| write_quoted(hint, w))
        .unwrap();
    String::from_utf8(out).unwrap()
}

const STRINGS: [(&str, &str); 18] = [
    ("plain", r#""plain""#),
    ("a\"b", r#""a\"b""#),
    ("a\\b", r#""a\\b""#),
    ("a\nb\rc\td", r#""a\nb\rc\td""#),
    ("\u{8}\u{c}", r#""\b\f""#),
    ("\u{0}", r#""\u0000""#),
    ("\u{1}\u{1f}", r#""\u0001\u001f""#),
    ("\u{b}\u{e}", r#""\u000b\u000e""#),
    ("\u{2028}\u{2029}", r#""\u2028\u2029""#),
    ("<>&", r#""<>&""#),
    ("\u{7f}", r#""\u007f""#),
    ("\u{80}\u{9b}\u{9f}", r#""\u0080\u009b\u009f""#),
    ("\u{a0}\u{a1}", "\"\u{a0}\u{a1}\""),
    ("\u{a0}\u{2027}\u{202a}€", "\"\u{a0}\u{2027}\\u202a€\""),
    (
        "ab\u{2028}é\u{85}cd\"e\\f\u{7f}g",
        r#""ab\u2028é\u0085cd\"e\\f\u007fg""#,
    ),
    ("café ☃ 😀", r#""café ☃ 😀""#),
    ("\u{fffd}", "\"\u{fffd}\""),
    ("", r#""""#),
];

#[test]
fn json_strings() {
    for (text, want) in STRINGS {
        assert_eq!(Json::string(text).as_str(), want, "{text:?}");
    }
}

/// Runs of what is escaped, of every length around the parts that are
/// written at a time, in words that are escaped too.
#[test]
fn a_long_quoted_text_is_the_json_of_its_shell_form() {
    let err =
        Error::new(Code::Io, errs::Fail::of(&std::io::Error::other("m")));
    for (byte, len) in ["\\", "'", "\"", "é"]
        .iter()
        .flat_map(|b| (0..=260).map(move |len| (b, len)))
    {
        let quoted = format!("a{}", byte.repeat(len));
        let mut shell = b"\"'".to_vec();
        SHELL.write(quoted.as_bytes(), &mut shell).unwrap();
        shell.extend_from_slice(b"'\"");
        let want = Json::string(&String::from_utf8(shell).unwrap());
        let hint = Drawn {
            hint: "\"''\"".into(),
            quoted: Some(Guard(quoted.into())),
        };
        let object = hinted_object(&err, Some(&hint));
        let field = format!("\"hint\":{}}}\n", want.as_str());
        assert!(object.ends_with(&field), "{byte} {len}: {object}");
    }
}

const BYTES: [(&[u8], &str); 6] = [
    (b"abc", "\"abc\""),
    (b"caf\xe9", "\"caf\u{fffd}\""),
    (b"a\xe2\x80b", "\"a\u{fffd}\u{fffd}b\""),
    (b"\xff\xfe", "\"\u{fffd}\u{fffd}\""),
    ("é".as_bytes(), "\"é\""),
    (b"\xf0\x9f\x98", "\"\u{fffd}\u{fffd}\u{fffd}\""),
];

#[test]
fn invalid_bytes_become_one_replacement_each() {
    for (bytes, want) in BYTES {
        assert_eq!(Json::bytes(bytes).as_str(), want, "{bytes:?}");
    }
}

/// An error with a task: the task's fields follow `hint`, the extra
/// fields follow in key order, and a repeated `nr` is kept.
#[test]
fn error_fields_with_an_task() {
    let task = Ref {
        nr: Nr::new(5).unwrap(),
        source: Source::Todo,
        id: Some("k3f9".to_owned()),
    };
    let err = Error::new(
        Code::NoTask,
        errs::Fail::of(&std::io::Error::other("no task 5")),
    )
    .with_task(task)
    .with_field("nr", ErrField::Int(5));
    assert_eq!(
        error_object(err),
        concat!(
            r#"{"code":"no_task","exit":3,"message":"no task 5","hint":null,"#,
            r#""nr":5,"source":"todo","id":"k3f9","nr":5}"#,
            "\n"
        )
    );
}

#[test]
fn a_task_without_an_id_has_a_null_id() {
    let task = Ref {
        nr: Nr::new(2).unwrap(),
        source: Source::Done,
        id: None,
    };
    let err =
        Error::new(Code::NoTask, errs::Fail::of(&std::io::Error::other("x")))
            .with_task(task);
    let tail = "\"nr\":2,\"source\":\"done\",\"id\":null}\n";
    assert!(error_object(err).ends_with(tail));
}

#[test]
fn extra_fields_of_every_kind() {
    let r = |n| Ref {
        nr: Nr::new(n).unwrap(),
        source: Source::Todo,
        id: None,
    };
    let err =
        Error::new(Code::Blocked, errs::Fail::of(&std::io::Error::other("m")))
            .with_hint(errs::Hint::KeptIn("h".to_owned()))
            .with_field("a_null", ErrField::Null)
            .with_field("b_int", ErrField::Int(-3))
            .with_field("c_str", ErrField::Str("s\"".to_owned()))
            .with_field("d_strs", ErrField::Strs(vec!["x".into(), "y".into()]))
            .with_field("e_ref", ErrField::Ref(r(1)))
            .with_field("f_refs", ErrField::Refs(vec![r(2), r(3)]))
            .with_field("g_none", ErrField::Refs(vec![]));
    assert_eq!(
        error_object(err),
        concat!(
            r#"{"code":"blocked","exit":3,"message":"m","hint":"your text is in h","#,
            r#""a_null":null,"b_int":-3,"c_str":"s\"","#,
            r#""d_strs":["x","y"],"#,
            r#""e_ref":{"nr":1,"source":"todo","id":null},"#,
            r#""f_refs":[{"nr":2,"source":"todo","id":null},"#,
            r#"{"nr":3,"source":"todo","id":null}],"g_none":[]}"#,
            "\n"
        )
    );
}

#[test]
fn field_constructors() {
    let fields = [
        Field::bool("t", true),
        Field::bool("f", false),
        Field::new("n", Json::null()),
        Field::int("i", 7),
        Field::string("s", "x"),
        Field::opt_string("o", None),
        Field::strs("l", &["a", "b"]),
        Field::array("r", [Json::int(1), Json::null()]),
        Field::new("obj", Json::object(&[Field::bool("k", true)])),
    ];
    assert_eq!(
        json_object(&fields),
        concat!(
            r#"{"t":true,"f":false,"n":null,"i":7,"s":"x","o":null,"#,
            r#""l":["a","b"],"r":[1,null],"obj":{"k":true}}"#
        )
    );
    assert_eq!(json_object(&[]), "{}");
    assert_eq!(Json::array([]).as_str(), "[]");
}

#[test]
fn lines_keep_their_bytes() {
    let mut out = Vec::new();
    write_lines(
        &mut out,
        "/dev/stdout",
        &[b"caf\xe9".to_vec(), b"x".to_vec()],
    )
    .unwrap();
    assert_eq!(out, b"caf\xe9\nx\n");
    let mut out = Vec::new();
    write_lines(&mut out, "/dev/stdout", &[] as &[Vec<u8>]).unwrap();
    assert_eq!(out, b"");
    write_lines(&mut out, "/dev/stdout", &[Vec::new()]).unwrap();
    assert_eq!(out, b"\n");
}

/// A stream that refuses every write.
struct Broken(std::io::ErrorKind);

impl std::io::Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(self.0.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_failed_write_names_the_stream_in_the_system_s_words() {
    let mut out = Broken(std::io::ErrorKind::BrokenPipe);
    let err =
        write_lines(&mut out, "/dev/stdout", &[b"x".to_vec()]).unwrap_err();
    assert_eq!(err.code(), Code::Io);
    assert_eq!(
        err.message(),
        "write output: write /dev/stdout: broken pipe"
    );
    let err =
        write_lines(&mut out, "/dev/stderr", &[b"x".to_vec()]).unwrap_err();
    assert_eq!(
        err.message(),
        "write output: write /dev/stderr: broken pipe"
    );
    let fields = [Field::streamed("s")];
    let mut out = Broken(std::io::ErrorKind::BrokenPipe);
    let err =
        write_object(&mut out, "/dev/stdout", &fields, |w| w.write_all(b"[]"))
            .unwrap_err();
    assert_eq!(
        err.message(),
        "write output: write /dev/stdout: broken pipe"
    );
    // held to the end, and too long for that
    for len in [1, 5000] {
        let err = write_whole(&mut out, "/dev/stdout", |w| {
            write_lines(w, "/dev/stdout", &[vec![b'x'; len]])
        })
        .unwrap_err();
        assert_eq!(
            err.message(),
            "write output: write /dev/stdout: broken pipe",
            "{len}"
        );
    }
}

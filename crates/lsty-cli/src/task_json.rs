//! The task object of the JSON output.

use std::{
    io::{self, Write},
    os::unix::ffi::OsStrExt as _,
    path::Path,
};

use jiff::Timestamp;
use lsty_core::{
    links::{Link, links},
    list::{Snapshot, Task},
    todotxt::{Kind, Line, Tags, TokenView},
};

use crate::{
    jsonw::{self, Arr, Obj},
    output::{Json, ref_json},
};

/// What a task is rendered against: its snapshot and the home folder
/// that `file:~/…` links lie under.
pub(crate) struct TaskJson<'a> {
    /// The snapshot the tasks come from.
    pub snap: &'a Snapshot,
    /// The home folder, when there is one.
    pub home: Option<&'a Path>,
}

impl TaskJson<'_> {
    /// The JSON objects of `tasks`, in order, written into one string.
    pub(crate) fn objects(&self, tasks: &[&Task]) -> Json {
        let mut out = Vec::new();
        // Writing to memory cannot fail.
        self.write_array(&mut out, tasks.iter().copied()).ok();
        Json::raw(String::from_utf8(out).unwrap_or_default())
    }

    /// Writes the JSON array of `tasks` to `w`, one task at a time.
    pub(crate) fn write_array<'t>(
        &self,
        w: &mut dyn Write,
        tasks: impl Iterator<Item = &'t Task>,
    ) -> io::Result<()> {
        let mut text = String::new();
        w.write_all(b"[")?;
        for (i, task) in tasks.enumerate() {
            text.clear();
            if i > 0 {
                text.push(',');
            }
            jsonw::object(&mut text, |obj| self.write(obj, task));
            w.write_all(text.as_bytes())?;
        }
        w.write_all(b"]")
    }

    fn write(&self, obj: &mut Obj<'_>, task: &Task) {
        let line = self.snap.line(task);
        // The repeats before the text grows, so that the table they are
        // found with does not add to the peak.
        let (tags, repeats) = (line.tags(), line.repeats());
        self.identity(obj, task, repeats);
        self.dates_and_tags(obj, task, &tags);
        self.state(obj, task);
    }

    fn identity(
        &self,
        obj: &mut Obj<'_>,
        task: &Task,
        repeats: Vec<TokenView<'_>>,
    ) {
        let line = self.snap.line(task);
        let priority = line.effective_priority().map(|p| p.to_string());
        obj.int("nr", i64::from(task.nr().get()));
        obj.string("source", task.source().as_str());
        obj.bytes("raw", line.raw());
        obj.bool("done", !task.is_open());
        obj.bool("wontdo", self.snap.is_wontdo(task));
        obj.opt_string("priority", priority.as_deref());
        obj.opt_string("created", line.created());
        obj.opt_string("completed", line.completed());
        obj.bytes("description", line.description());
        obj.bytes("text", &line.text());
        names(obj, "projects", line, Kind::Project);
        names(obj, "contexts", line, Kind::Context);
        tag_pairs(obj, line, repeats);
    }

    fn dates_and_tags(&self, obj: &mut Obj<'_>, task: &Task, tags: &Tags<'_>) {
        let line = self.snap.line(task);
        let rec = rec_text(line, tags);
        let instant = |at: Option<Timestamp>| {
            at.map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
        };
        obj.opt_string("due", tags.due);
        obj.opt_string("threshold", tags.threshold);
        obj.opt_bytes("rec", rec);
        obj.opt_bytes("id", self.snap.found_text(task));
        obj.array("deps", |arr| {
            for dep in tags.distinct_deps().iter() {
                arr.bytes(dep);
            }
        });
        obj.opt_string("started", instant(task.started()).as_deref());
        obj.opt_string("ended", instant(task.ended()).as_deref());
        obj.opt_bytes("owner", tags.owner);
    }

    fn state(&self, obj: &mut Obj<'_>, task: &Task) {
        obj.string("state", task.state().as_str());
        obj.bool("blocked", task.blocked());
        obj.array("blockers", |arr| self.blockers(arr, task));
        obj.array("dangling", |arr| {
            for id in self.snap.dangling(task) {
                arr.bytes(id);
            }
        });
        obj.bool("cycle", task.cycle());
        obj.bool("later", task.later());
        obj.array("files", |arr| self.files(arr, task));
    }

    fn blockers(&self, arr: &mut Arr<'_>, task: &Task) {
        for blocker in self.snap.blockers_of(task) {
            arr.raw(ref_json(&self.snap.ref_of(blocker)).as_str());
        }
    }

    /// Every link of the task, as `gx` numbers them.
    fn files(&self, arr: &mut Arr<'_>, task: &Task) {
        for link in links(self.snap, task, self.home) {
            arr.object(|obj| match &link {
                Link::File(file) => {
                    obj.string("kind", "file");
                    obj.bytes("raw", &file.raw);
                    obj.bytes("path", file.path.as_os_str().as_bytes());
                    obj.bool("exists", file.path.exists());
                }
                Link::Url(url) => {
                    obj.string("kind", "url");
                    obj.bytes("url", url);
                }
            });
        }
    }
}

/// The text of the first `rec:` tag of `line`, if its value parses.
pub(crate) fn rec_text<'a>(
    line: &'a Line,
    tags: &Tags<'_>,
) -> Option<&'a [u8]> {
    tags.rec?;
    line.tokens().find(|t| t.is_tag(b"rec")).map(|t| t.value)
}

fn names(obj: &mut Obj<'_>, key: &str, line: &Line, kind: Kind) {
    obj.array(key, |arr| {
        for token in line.of_kind(kind) {
            arr.bytes(token.value);
        }
    });
}

/// Every tag of `line` as a key and value, under `tags`, and under
/// `extra` its `repeats`, which do not count.
fn tag_pairs(obj: &mut Obj<'_>, line: &Line, repeats: Vec<TokenView<'_>>) {
    obj.array("tags", |arr| pairs(arr, line.of_kind(Kind::Tag)));
    obj.array("extra", |arr| pairs(arr, repeats));
}

/// Each tag of `tags` as a key and value.
fn pairs<'a>(
    arr: &mut Arr<'_>,
    tags: impl IntoIterator<Item = TokenView<'a>>,
) {
    for token in tags {
        arr.array(|pair| {
            pair.bytes(token.key);
            pair.bytes(token.value);
        });
    }
}

//! What the popup offers for a word: names, keys, the open tasks for
//! `dep:` and the files for `file:`. The names and the open tasks are
//! collected once for each reading of the files, not for each key.

use std::{
    borrow::Cow, cell::OnceCell, collections::BTreeSet, fs,
    os::unix::ffi::OsStrExt, path::Path,
};

use lsty_cli::{Places, place_name};
use lsty_core::{
    case::lower,
    errs::{self, Nr, Source},
    list::{Snapshot, Task, TaskId},
    query::{is_upper, sigil, write_name},
    todotxt::{FileLink, Kind, Line},
};

use crate::{
    complete::{Candidate, Put},
    model::Model,
    prompt::{KNOWN_KEYS, matching},
    reldate::{Today, date_cell},
    track::place_of,
};

/// The fewest characters of a word that complete as a key.
const MIN_KEY_WORD: usize = 2;
/// What separates the parts of the label of a task.
pub(crate) const GAP: &str = "  ";
/// The keys the popup offers besides those of the tag prompt.
const MORE_KEYS: [&str; 3] = ["started:", "ended:", "owner:"];

/// An open task of the todo file, as `dep:` offers it.
#[derive(Debug)]
struct Open {
    id: TaskId,
    nr: Nr,
    /// The id the line has.
    given: Option<String>,
    text: String,
    lower: String,
    tail: String,
}

/// The projects or the contexts, each once, sigil and all: as a task's
/// text writes them, and as a filter term spells them, quoted when the
/// plain form would not read back as the name.
#[derive(Debug)]
struct Names {
    written: Vec<String>,
    spelled: Vec<String>,
}

impl Names {
    fn of(kind: Kind, names: &BTreeSet<&[u8]>) -> Self {
        let sigil = sigil(kind);
        Self {
            written: names
                .iter()
                .map(|n| format!("{sigil}{}", errs::lossy(n)))
                .collect(),
            spelled: names.iter().map(|n| write_name(kind, n)).collect(),
        }
    }
}

/// What the candidates are made of, for one reading and one day.
#[derive(Debug)]
pub(crate) struct Sources {
    serial: u32,
    projects: Names,
    contexts: Names,
    open: Vec<Open>,
}

impl Sources {
    fn of(snap: &Snapshot, today: Today) -> Self {
        let mut projects = BTreeSet::new();
        let mut contexts = BTreeSet::new();
        let mut open = Vec::new();
        for task in snap.tasks() {
            let line = snap.line(task);
            projects.extend(names_of(line, Kind::Project));
            contexts.extend(names_of(line, Kind::Context));
            if task.source() == Source::Todo && task.is_open() {
                open.push(open_task(snap, task, line, today));
            }
        }
        Self {
            serial: snap.serial(),
            projects: Names::of(Kind::Project, &projects),
            contexts: Names::of(Kind::Context, &contexts),
            open,
        }
    }
}

/// The names of the projects or contexts of the line, without sigil.
fn names_of(line: &Line, kind: Kind) -> impl Iterator<Item = &[u8]> {
    line.tokens()
        .filter(move |t| t.kind == kind)
        .map(|t| t.value)
}

/// The kind of name `word` starts as: a project for `+`, a context for
/// `@`.
pub(crate) fn name_kind(word: &str) -> Option<Kind> {
    match word.as_bytes().first() {
        Some(b'+') => Some(Kind::Project),
        Some(b'@') => Some(Kind::Context),
        _ => None,
    }
}

/// The tokens of `kind` of the line, as written.
pub(crate) fn tokens_of(
    line: &Line,
    kind: Kind,
) -> impl Iterator<Item = &[u8]> {
    line.tokens()
        .filter(move |t| t.kind == kind)
        .map(|t| t.name_text())
}

fn open_task(snap: &Snapshot, task: &Task, line: &Line, today: Today) -> Open {
    let text = errs::lossy(&line.text());
    Open {
        id: task.task_id(),
        nr: task.nr(),
        given: snap.id_of(task).map(errs::lossy),
        lower: lower(&text),
        tail: tail_of(task, line, &text, today),
        text,
    }
}

/// The label of a task in the popup after its number: text, tags, due.
fn tail_of(task: &Task, line: &Line, text: &str, today: Today) -> String {
    let tags: Vec<String> = line
        .tokens()
        .filter(|t| matches!(t.kind, Kind::Project | Kind::Context))
        .map(|t| errs::lossy(t.name_text()))
        .collect();
    let due = date_cell(task, line, today).text;
    let parts = [text, &tags.join(" "), &due];
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(GAP)
}

impl Model {
    /// Collects the names and the open tasks again for a new reading,
    /// which a new day also makes.
    fn refresh_sources(&mut self) {
        let fresh = self
            .sources
            .as_ref()
            .is_some_and(|s| s.serial == self.snap.serial());
        if !fresh {
            let today = self.today();
            self.sources = Some(Sources::of(&self.snap, today));
        }
    }

    /// The candidates for the word that ends at the cursor.
    pub(crate) fn candidates_for(&mut self, word: &str) -> Vec<Candidate> {
        if let Some(typed) = word.strip_prefix("dep:") {
            return self.dep_candidates(typed);
        }
        if let Some(typed) = word.strip_prefix("file:") {
            return self.file_candidates(typed);
        }
        if let Some(kind) = name_kind(word) {
            return self.name_candidates(kind, word);
        }
        if word.chars().count() >= MIN_KEY_WORD && !word.contains(':') {
            return key_candidates(word);
        }
        Vec::new()
    }

    /// The projects or the contexts that match `word`, sigil and all:
    /// those that start with it, then those with a part that does, then
    /// those that hold it. Inserted as written: task text never quotes
    /// a name.
    fn name_candidates(&mut self, kind: Kind, word: &str) -> Vec<Candidate> {
        matching(self.name_pool(kind, false), word)
            .into_iter()
            .map(Candidate::plain)
            .collect()
    }

    /// The projects or the contexts of both files, each once: as a task's
    /// text writes them, or `in_filter`, as a filter term spells them.
    pub(crate) fn name_pool(
        &mut self,
        kind: Kind,
        in_filter: bool,
    ) -> &[String] {
        self.refresh_sources();
        self.sources.as_ref().map_or_default(|s| {
            let names = if kind == Kind::Context {
                &s.contexts
            } else {
                &s.projects
            };
            if in_filter {
                names.spelled.as_slice()
            } else {
                names.written.as_slice()
            }
        })
    }

    /// The `key:value` words of the tasks of both files whose key is
    /// `key`, whatever the case, as written. A repeat is left to
    /// `matching`.
    pub(crate) fn value_pool(&self, key: &str) -> Vec<String> {
        let key = key.as_bytes();
        self.snap
            .tasks()
            .iter()
            .flat_map(|task| self.snap.line(task).tokens())
            .filter(|t| t.kind == Kind::Tag && t.key.eq_ignore_ascii_case(key))
            .map(|t| errs::lossy(t.text))
            .collect()
    }

    /// The popup lines for the words `texts`: a `dep:` word shows the
    /// task that has its id, as `dep:` candidates do, any other word
    /// (or an id with no one task) shows itself.
    pub(crate) fn labelled(&self, texts: Vec<String>) -> Vec<Candidate> {
        let today = self.today();
        let places = OnceCell::new();
        texts
            .into_iter()
            .map(|text| {
                let label = text
                    .strip_prefix("dep:")
                    .and_then(|id| self.snap.by_id(id).ok())
                    .map_or_else(
                        || text.clone(),
                        |task| {
                            let line = self.snap.line(task);
                            let own = errs::lossy(&line.text());
                            self.labelled_task(
                                places.get_or_init(|| self.lines()),
                                task,
                                tail_of(task, line, &own, today),
                            )
                        },
                    );
                Candidate {
                    label,
                    put: Put::Text(text),
                }
            })
            .collect()
    }

    /// The open tasks whose text holds `typed`, as far as they can be
    /// waited for by the task being edited.
    fn dep_candidates(&mut self, typed: &str) -> Vec<Candidate> {
        self.refresh_sources();
        let Some(sources) = &self.sources else {
            return Vec::new();
        };
        let Some(draft) = &self.edit else {
            return Vec::new();
        };
        let folded = !typed.chars().any(is_upper);
        let waits = self.waits_for();
        let me = self.edited_task();
        let places = self.lines();
        let waiting = me.map_or_default(|me| self.snap.waiting_on(me));
        sources
            .open
            .iter()
            .filter(|o| {
                let text = if folded { &o.lower } else { &o.text };
                text.contains(typed)
            })
            .filter_map(|o| {
                if waiting.get(o.id.index()) == Some(&true) {
                    return None;
                }
                let id = o.given.clone().or_else(|| {
                    let grant =
                        draft.comp.grants.iter().find(|g| g.is_of(o.nr));
                    grant.map(|g| g.id().to_string())
                });
                if id
                    .as_ref()
                    .is_some_and(|id| waits.iter().any(|w| w == id.as_bytes()))
                {
                    return None;
                }
                let put = id.map_or_else(
                    || Put::NeedsId(o.id),
                    |id| Put::Text(format!("dep:{id}")),
                );
                Some(Candidate {
                    label: self.snap.task(o.id).map_or_else(
                        || o.tail.clone(),
                        |t| self.labelled_task(&places, t, o.tail.clone()),
                    ),
                    put,
                })
            })
            .collect()
    }

    /// `tail` after the name of a todo-file task (a done-file task has no
    /// number in the list), as a message names it.
    fn labelled_task(
        &self,
        places: &Places,
        task: &Task,
        tail: String,
    ) -> String {
        if task.source() == Source::Todo {
            format!(
                "{}{GAP}{tail}",
                place_name(
                    places.get(&place_of(task)).copied(),
                    &self.snap,
                    task
                )
            )
        } else {
            tail
        }
    }

    /// The task of the draft; none for a new task or one that is gone.
    fn edited_task(&self) -> Option<TaskId> {
        let draft = self.edit.as_ref()?;
        if !draft.replacing() {
            return None;
        }
        let (source, nr) = draft.place()?;
        self.snap.at(source, nr).map(Task::task_id)
    }

    /// The ids the draft already waits for, leaving out the word being
    /// completed.
    fn waits_for(&self) -> Vec<Vec<u8>> {
        let Some(draft) = &self.edit else {
            return Vec::new();
        };
        let mut text: Vec<char> = draft.field.text.clone();
        if let Some(p) = &draft.comp.popup {
            text.drain(p.from.min(text.len())..p.to.min(text.len()));
        }
        let text: String = text.into_iter().collect();
        Line::parse(text)
            .tags()
            .deps
            .iter()
            .map(|d| d.to_vec())
            .collect()
    }

    /// The entries of the folder that `typed` names, whose names start
    /// with the last part of `typed`.
    fn file_candidates(&self, typed: &str) -> Vec<Candidate> {
        let decoded = FileLink::decode(typed.as_bytes());
        let cut = decoded
            .iter()
            .rposition(|b| *b == b'/')
            .map_or(0, |i| i + 1);
        let (folder, last) = decoded.split_at(cut);
        let link = FileLink {
            raw: &[],
            decoded: Cow::Borrowed(folder),
        };
        let todo = &self.snap.found().todo;
        let dir = todo.parent().unwrap_or_else(|| Path::new(""));
        let home = self.deps.home.as_deref().unwrap_or_else(|| Path::new(""));
        let dir = link.resolve(dir, home);
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut names: Vec<(Vec<u8>, bool)> = entries
            .filter_map(Result::ok)
            .filter(|e| offered_name(e.file_name().as_bytes(), last))
            .map(|e| (e.file_name().as_bytes().to_vec(), is_folder(&e)))
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|(name, folder_mark)| {
                file_candidate(folder, name, folder_mark)
            })
            .collect()
    }
}

/// The candidate for an entry named `name` of the folder `folder`.
fn file_candidate(
    folder: &[u8],
    mut name: Vec<u8>,
    is_dir: bool,
) -> Candidate {
    if is_dir {
        name.push(b'/');
    }
    let path = [folder, &name].concat();
    let encoded = FileLink::encode(&path);
    Candidate {
        label: errs::lossy(&name),
        put: Put::Text(format!("file:{}", errs::lossy(&encoded))),
    }
}

/// Whether the name starts with the typed part, and is not hidden unless
/// the typed part starts with a dot too.
fn offered_name(name: &[u8], last: &[u8]) -> bool {
    name.starts_with(last)
        && (!name.starts_with(b".") || last.starts_with(b"."))
}

/// Whether the entry is a folder, or a link to one.
fn is_folder(entry: &fs::DirEntry) -> bool {
    let Ok(kind) = entry.file_type() else {
        return false;
    };
    if kind.is_symlink() {
        return fs::metadata(entry.path()).is_ok_and(|m| m.is_dir());
    }
    kind.is_dir()
}

/// The keys that start with `word`, whatever the case. Only the start: this
/// popup opens by itself on plain text and `<CR>` takes its first
/// candidate, so a word that is merely part of a key (`art`, `ted`) must
/// not offer one.
fn key_candidates(word: &str) -> Vec<Candidate> {
    let mut keys: Vec<&str> =
        KNOWN_KEYS.iter().chain(MORE_KEYS.iter()).copied().collect();
    keys.sort_unstable();
    let word = lower(word);
    keys.into_iter()
        .filter(|k| lower(k).starts_with(&word))
        .map(|k| Candidate::plain(k.to_owned()))
        .collect()
}

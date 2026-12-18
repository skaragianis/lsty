//! `:theme` without a name: a popup of the themes. The one selected is
//! shown at once; the one chosen is saved to the config file, and
//! closing the popup brings back the theme it opened over. At 16 colours
//! the built-in themes look the same, and the popup's title says so.

use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    os::fd::{AsFd, OwnedFd},
    path::Path,
};

use lsty_core::{
    case::lower,
    errs::{Clause, Fail, Failed, Invalid, Notice, Screen, Sys},
    fsio::{self, OsHooks},
    keys::{Action, Fed, Mode, Outcome},
    theme::{self, Profile, Slot, Theme},
};
use ratatui::{buffer::Buffer, layout::Rect};
use rustix::{
    fs::{CWD, FileType, Mode as Perm, OFlags, fstat, openat},
    io::Errno,
};
use toml::de::{DeTable, DeValue};

use crate::{
    chips::title_path,
    cmdline::full_name,
    field::{Field, filter_keys},
    layout::{BORDER, cells},
    line::{Line, LineKind},
    messages,
    model::Model,
    motion::Step,
    output::prompt_cursor,
    sizes::Sizes,
    store::{at, quoted, reason, save, saved_err},
    styles::Styles,
    text::{Span, fit, pad, titled_spans, width_of, window},
};

const TITLE: &str = "Theme";
/// How many themes show at once.
const ROWS: usize = 5;
/// The least width inside the borders.
const MIN_INNER: usize = 24;
/// The key of the theme in the config file.
const KEY: &str = "theme";
/// A key of the config file and the TOML text of its new value.
pub(crate) struct Edit<'a> {
    pub(crate) key: &'a str,
    pub(crate) value: String,
}

/// The themes to choose from, the filter on them and the theme to go
/// back to.
#[derive(Debug)]
pub(crate) struct ThemePicker {
    names: Vec<String>,
    /// The names that hold the filter, as indices into `names`.
    shown: Vec<usize>,
    /// The selected entry of `shown`.
    at: usize,
    /// The first entry of `shown` in view.
    top: usize,
    filter: String,
    /// The filter while it is typed.
    field: Option<Field>,
    /// The name of the theme shown now.
    showing: String,
}

impl ThemePicker {
    fn new(names: Vec<String>, current: &str) -> Self {
        let at = names.iter().position(|n| n == current).unwrap_or(0);
        let mut picker = Self {
            shown: (0..names.len()).collect(),
            names,
            at,
            top: 0,
            filter: String::new(),
            field: None,
            showing: current.to_owned(),
        };
        picker.top =
            window(picker.top, picker.at, picker.shown.len(), picker.wanted());
        picker
    }

    /// The text the names are filtered by.
    fn query(&self) -> String {
        self.field
            .as_ref()
            .map_or(self.filter.as_str(), Field::text)
            .to_owned()
    }

    /// The name selected, if any holds the filter.
    fn selected(&self) -> Option<&str> {
        let index = *self.shown.get(self.at)?;
        self.names.get(index).map(String::as_str)
    }

    /// How many rows the popup has when there is room.
    fn wanted(&self) -> usize {
        ROWS.min(self.names.len()).max(1)
    }

    /// Moves the selection, staying on the list.
    fn go(&mut self, step: Step, rows: usize) {
        let len = self.shown.len();
        let top = window(self.top, self.at, len, rows);
        let pane = Sizes::flat(len, rows);
        (self.at, self.top) = step.to(pane, Some(self.at), top);
    }

    /// Lists the names that hold the filter, keeping the selected one
    /// when it still does.
    fn refilter(&mut self, rows: usize) {
        let was = self.shown.get(self.at).copied();
        let query = self.query();
        self.shown = (0..self.names.len())
            .filter(|&i| self.names.get(i).is_some_and(|n| holds(n, &query)))
            .collect();
        self.at = was
            .and_then(|w| self.shown.iter().position(|&i| i == w))
            .unwrap_or(0);
        self.top = window(0, self.at, self.shown.len(), rows);
    }

    /// The filter and which of the names show in `rows` from `top`,
    /// when not all of them do.
    fn foot(&self, rows: usize, top: usize) -> String {
        let filter = if self.field.is_some() || !self.filter.is_empty() {
            format!(" /{} ", self.query())
        } else {
            String::new()
        };
        let range = if self.shown.len() > rows {
            let last = (top + rows).min(self.shown.len());
            format!(" {}-{last} of {} ", top + 1, self.shown.len())
        } else {
            String::new()
        };
        format!("{filter}{range}")
    }

    /// The width inside the borders.
    fn inner(&self) -> usize {
        let widest = self
            .names
            .iter()
            .map(|n| width_of(n) + 2)
            .max()
            .unwrap_or(0);
        widest.max(MIN_INNER)
    }
}

/// Whether `name` holds `query`, ignoring case unless `query` has a
/// capital.
fn holds(name: &str, query: &str) -> bool {
    if query.chars().any(lsty_core::query::is_upper) {
        name.contains(query)
    } else {
        lower(name).contains(query)
    }
}

impl Model {
    /// `:theme` without a name: opens the popup on the theme in use.
    pub(crate) fn open_themes(&mut self) {
        let (themes, cwd) = (&self.deps.themes, &self.deps.cwd);
        let names = theme::names(themes, cwd, self.deps.config.no_config);
        self.choosing = Some(ThemePicker::new(names, &self.deps.config.theme));
        self.previewed = Some(self.deps.theme.clone());
        self.preview_theme();
        if let Some(matcher) = self.matchers.get_mut(&Mode::Picker) {
            matcher.reset();
        }
    }

    /// Whether the filter of the theme picker is being typed.
    pub(crate) fn typing_theme(&self) -> bool {
        self.theme_field().is_some()
    }

    /// The filter of the theme picker, while it is being typed.
    pub(crate) fn theme_field(&self) -> Option<&Field> {
        self.choosing.as_ref()?.field.as_ref()
    }

    /// Shows theme `name` at once, with the first warning its file gave.
    pub(crate) fn show_theme(&mut self, name: &str) {
        let (themes, cwd) = (&self.deps.themes, &self.deps.cwd);
        let (no_config, profile) =
            (self.deps.config.no_config, self.deps.profile);
        let (theme, warnings) =
            theme::load(name, themes, cwd, no_config, profile);
        self.use_theme(theme);
        if let Some(w) = warnings.first() {
            let (source, words) = (w.source.clone(), w.said.clone());
            self.warn(Clause::Screen(Screen::Warning(source, words, None)));
        }
    }

    /// Says so when `:theme NAME` chose a built-in at 16 colours.
    pub(crate) fn say_alike(&mut self) {
        if self.deps.profile == Profile::Ansi && !self.deps.theme.from_file() {
            self.message.say(messages::notice(Notice::Alike));
        }
    }

    /// The popup's title. At 16 colours it says what `:theme NAME` says
    /// there, so that nobody has to find out by trying; status line
    /// messages go with the next key.
    fn themes_title(&self) -> String {
        let title = if self.deps.profile == Profile::Ansi {
            Notice::Alike.words()
        } else {
            TITLE
        };
        format!(" {title} ")
    }

    /// Shows the theme named by the candidate the `:` line stepped to,
    /// or brings back the one before when no name is in the text.
    pub(crate) fn preview_completed(&mut self) {
        let Some(name) = self.completed_theme() else {
            self.end_preview();
            return;
        };
        if self.previewed.is_none() {
            self.previewed = Some(self.deps.theme.clone());
        }
        self.show_theme(&name);
    }

    /// Brings back the theme in use before the `:` line or the popup
    /// showed another.
    pub(crate) fn end_preview(&mut self) {
        if let Some(theme) = self.previewed.take() {
            self.use_theme(theme);
        }
    }

    /// Draws with `theme` from now on.
    fn use_theme(&mut self, theme: Theme) {
        self.deps.theme = theme;
        self.styles = Styles::new(&self.deps.theme, self.deps.profile);
    }

    /// The theme name in the text of `:theme NAME`, when it is the
    /// candidate the completion stepped to.
    fn completed_theme(&self) -> Option<String> {
        let Some(Line {
            field,
            comp,
            kind: LineKind::Command,
            ..
        }) = &self.line
        else {
            return None;
        };
        let chosen = comp.as_ref()?.chosen()?;
        let text = field.text();
        let mut words = text.split_whitespace();
        let command = words.next()?;
        let (name, rest) = (words.next()?, words.next());
        (full_name(command).is_ok_and(|c| c == "theme")
            && name == chosen
            && rest.is_none())
        .then(|| name.to_owned())
    }

    /// The keys of the theme picker.
    pub(crate) fn theme_keys(&mut self, fed: &Fed) {
        if self.typing_theme() {
            self.theme_filter_keys(fed);
            return;
        }
        let Outcome::Matched { action, count } = fed.outcome else {
            return;
        };
        self.theme_action(action, count);
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the theme picker takes four actions and the motions"
    )]
    fn theme_action(&mut self, action: Action, count: usize) {
        let rows = self.theme_rows();
        let Some(picker) = &mut self.choosing else {
            return;
        };
        match action {
            Action::Search => {
                picker.field = Some(Field::new(&picker.filter));
                if let Some(matcher) = self.matchers.get_mut(&Mode::Command) {
                    matcher.reset();
                }
                return;
            }
            Action::Accept => {
                self.choose_theme();
                return;
            }
            Action::Close => {
                self.close_themes();
                return;
            }
            _ => match Step::of(action, count, rows) {
                Some(step) => picker.go(step, rows),
                None => return,
            },
        }
        self.preview_theme();
    }

    /// The keys of the command table while the filter is typed.
    fn theme_filter_keys(&mut self, fed: &Fed) {
        let rows = self.theme_rows();
        let Some(picker) = &mut self.choosing else {
            return;
        };
        filter_keys(&mut picker.field, &mut picker.filter, fed);
        picker.refilter(rows);
        self.preview_theme();
    }

    /// Puts pasted text into the filter being typed.
    pub(crate) fn paste_theme(&mut self, text: &str) {
        let rows = self.theme_rows();
        let Some(picker) = &mut self.choosing else {
            return;
        };
        if let Some(field) = &mut picker.field {
            field.paste(text);
            picker.refilter(rows);
            self.preview_theme();
        }
    }

    /// Shows the selected theme, unless it is shown already.
    fn preview_theme(&mut self) {
        let Some(picker) = &mut self.choosing else {
            return;
        };
        let Some(name) = picker.selected().map(str::to_owned) else {
            return;
        };
        if picker.showing != name {
            picker.showing.clone_from(&name);
            self.show_theme(&name);
        }
    }

    /// Closes the popup and goes back to the theme it opened over.
    fn close_themes(&mut self) {
        self.choosing = None;
        self.end_preview();
    }

    /// Keeps the selected theme and saves it to the project config of the
    /// todo file, else the home one.
    fn choose_theme(&mut self) {
        let Some(name) = self
            .choosing
            .as_ref()
            .and_then(ThemePicker::selected)
            .map(str::to_owned)
        else {
            return;
        };
        self.choosing = None;
        self.previewed = None;
        self.deps.config.theme.clone_from(&name);
        match self.save_config(&[Edit {
            key: KEY,
            value: quoted(&name),
        }]) {
            None => {
                self.message.say(Clause::Screen(Screen::Theme(name, None)));
            }
            Some(Ok(path)) => {
                let path = Some(path);
                self.message.say(Clause::Screen(Screen::Theme(name, path)));
            }
            Some(Err(why)) => {
                let failed = Screen::Failed(Failed::SaveTheme, why);
                self.alert(Clause::Screen(failed));
            }
        }
    }

    /// Writes `edits` to the project config of the todo file when one
    /// applies, else the home one, and gives its path. `None` when there
    /// is no file to write: `--no-config` leaves the user's files alone.
    pub(crate) fn save_config(
        &self,
        edits: &[Edit<'_>],
    ) -> Option<Result<String, Fail>> {
        let deps = &self.deps;
        let project = deps.config.project_file.as_ref();
        let file = project
            .or(deps.config_file.as_ref())
            .filter(|_| !deps.config.no_config)?;
        let path = deps.cwd.join(file);
        let done = if project.is_some() {
            write_project(&path, edits)
        } else {
            write_options(&path, edits)
        };
        let shown = title_path(&path, deps.home.as_deref());
        Some(done.map(|()| shown))
    }

    /// The popup, centred over the list.
    fn themes_box(&self) -> Option<Rect> {
        let picker = self.choosing.as_ref()?;
        let pane = self.panes(self.dims()).list;
        let inner = picker.inner().max(width_of(&self.themes_title()));
        let w = cells(inner + BORDER).min(pane.width);
        let h = cells(picker.wanted() + BORDER).min(pane.height);
        Some(Rect::new(
            pane.x + (pane.width - w) / 2,
            pane.y + (pane.height - h) / 2,
            w,
            h,
        ))
    }

    /// How many rows of names the popup draws.
    fn theme_rows(&self) -> usize {
        self.themes_box().map_or(1, |at| {
            usize::from(at.height).saturating_sub(BORDER).max(1)
        })
    }

    /// Draws the theme picker over the list.
    pub(crate) fn draw_themes(&self, buf: &mut Buffer) {
        let (Some(picker), Some(at)) = (&self.choosing, self.themes_box())
        else {
            return;
        };
        crate::draw::clear(buf, at, &self.styles);
        let w = usize::from(at.width);
        let rows = usize::from(at.height).saturating_sub(BORDER);
        let inner = w.saturating_sub(BORDER);
        let first =
            window(picker.top, picker.at, picker.shown.len(), rows.max(1));
        let slot = Some(self.edge(&[self.focus]));
        let text = Some(self.title_slot(self.focus));
        let title = self.themes_title();
        let top = titled_spans(("┌", &title, "┐"), w, (slot, text));
        self.put_at(buf, (at.x, at.y), w, &top);
        for i in 0..rows {
            let entry = first + i;
            let name = picker
                .shown
                .get(entry)
                .and_then(|&n| picker.names.get(n))
                .map_or_default(|n| format!(" {n}"));
            let mut spans =
                fit(vec![Span::new(name, Some(Slot::Text))], inner);
            pad(&mut spans, inner, None);
            let mut row = vec![Span::new("│", slot)];
            row.extend(spans);
            row.push(Span::new("│", slot));
            let y = at.y + 1 + cells(i);
            self.put_at(buf, (at.x, y), w, &row);
            if entry == picker.at && entry < picker.shown.len() {
                let cells = Rect::new(at.x + 1, y, at.width - 2, 1);
                buf.set_style(cells, self.styles.fill(Slot::Selection));
            }
        }
        let foot = picker.foot(rows, first);
        let bottom = titled_spans(("└", &foot, "┘"), w, (slot, text));
        let y = at.y + at.height.saturating_sub(1);
        self.put_at(buf, (at.x, y), w, &bottom);
    }

    /// Where the text cursor is while the filter is typed: in the prompt
    /// on the bottom line of the popup.
    pub(crate) fn theme_cursor(&self) -> Option<(u16, u16)> {
        let field = self.choosing.as_ref()?.field.as_ref()?;
        prompt_cursor(self.themes_box()?, field)
    }
}

/// Sets `edits` in the config file at `path`, which is made when it
/// is missing; a link at the file is followed.
fn write_options(path: &Path, edits: &[Edit<'_>]) -> Result<(), Fail> {
    let fsio::Fetched { data, mode, .. } =
        fsio::read(path).map_err(|e| saved_err(path, &e))?;
    save(path, mode, edited(data, path, edits)?.as_bytes())
}

/// The text of the config file at `path`, which holds `data`, with
/// `edits` set.
fn edited(
    data: Vec<u8>,
    path: &Path,
    edits: &[Edit<'_>],
) -> Result<String, Fail> {
    let text =
        String::from_utf8(data).map_err(|_| at(path, Invalid::NotUtf8))?;
    edits.iter().try_fold(text, |text, Edit { key, value }| {
        with_option(&text, key, value).map_err(|why| match why {
            Unset::NotToml => at(path, Invalid::NotToml),
            Unset::Table => at(path, Invalid::TableNotValue((*key).into())),
        })
    })
}

/// Opens `entry` of the folder `from` without following a link. A link is
/// refused, said against `path`, which `folder` says is a folder.
fn open_in(
    from: impl AsFd,
    (entry, path, folder): (&OsStr, &Path, bool),
    flags: OFlags,
) -> Result<Option<OwnedFd>, Fail> {
    let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    match openat(from, entry, flags, Perm::empty()) {
        Ok(fd) => Ok(Some(fd)),
        Err(Errno::NOENT) => Ok(None),
        Err(Errno::LOOP | Errno::NOTDIR) => {
            Err(at(path, Sys::LinkOrNot(folder)))
        }
        Err(e) => Err(reason(path, &e.into())),
    }
}

/// Sets `edits` in the project config `<project>/.lsty/config.toml`,
/// which is made when it is missing. The project folder is opened once,
/// links followed, so a linked project saves; `.lsty` and the file are
/// opened and the new file made and renamed in the folder handles, never
/// by a path, so a link put there since is not followed.
fn write_project(path: &Path, edits: &[Edit<'_>]) -> Result<(), Fail> {
    let (Some(folder), Some(project), Some(file)) =
        (path.parent(), path.ancestors().nth(2), path.file_name())
    else {
        return Err(at(path, Sys::Unresolved));
    };
    let gone = || at(folder, Sys::Unresolved);
    let dir = OFlags::RDONLY | OFlags::DIRECTORY;
    let root = openat(CWD, project, dir, Perm::empty()).map_err(|_| gone())?;
    let lsty = folder.file_name().unwrap_or_default();
    let lsty_at = (lsty, folder, true);
    let lsty = open_in(root, lsty_at, dir)?.ok_or_else(gone)?;
    let old = open_in(
        &lsty,
        (file, path, false),
        OFlags::RDONLY | OFlags::NONBLOCK,
    )?
    .map(File::from);
    let (mut data, mut mode) = (Vec::new(), None);
    if let Some(mut old) = old {
        let stat = fstat(&old).map_err(|e| reason(path, &e.into()))?;
        if !FileType::from_raw_mode(stat.st_mode).is_file() {
            return Err(at(path, Sys::LinkOrNot(false)));
        }
        old.read_to_end(&mut data).map_err(|e| reason(path, &e))?;
        mode = Some(Perm::from_bits_truncate(stat.st_mode & 0o777));
    }
    let next = edited(data, path, edits)?;
    let target = fsio::Target {
        folder: lsty.as_fd(),
        file: fsio::Kept { path, mode },
    };
    fsio::write_in(target, next.as_bytes(), &OsHooks)
        .map_err(|e| saved_err(path, &e))
}

/// Why an option of a config file could not be set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unset {
    /// The file is not TOML.
    NotToml,
    /// The key is a table or an array of tables, which a value cannot
    /// replace.
    Table,
}

/// `text`, a config file, with `key` set to `value`, TOML text, and
/// everything else as it was.
fn with_option(text: &str, key: &str, value: &str) -> Result<String, Unset> {
    let table = DeTable::parse(text).map_err(|_| Unset::NotToml)?;
    let root = table.get_ref();
    let old = root.iter().find(|(k, _)| k.get_ref().as_ref() == key);
    if let Some((_, old)) = old {
        if tables(old.get_ref()) {
            return Err(Unset::Table);
        }
        let span = old.span();
        let (head, tail) = (text.get(..span.start), text.get(span.end..));
        let (Some(head), Some(tail)) = (head, tail) else {
            return Err(Unset::NotToml);
        };
        return checked(format!("{head}{value}{tail}"), key, value);
    }
    let line = format!("{key} = {value}\n");
    let (bom, rest) = text
        .strip_prefix(BOM)
        .map_or(("", text), |r| (&text[..BOM.len_utf8()], r));
    checked(format!("{bom}{line}{rest}"), key, value)
}

/// The byte order mark a file may start with.
const BOM: char = '\u{feff}';

/// Whether `value` is a table or an array of tables, which a name
/// cannot replace.
fn tables(value: &DeValue<'_>) -> bool {
    value.is_table()
        || value.as_array().is_some_and(|tasks| {
            !tasks.is_empty() && tasks.iter().all(|v| v.get_ref().is_table())
        })
}

/// `out`, when `key` reads back as `value`.
fn checked(out: String, key: &str, value: &str) -> Result<String, Unset> {
    let check = DeTable::parse(&out).map_err(|_| Unset::NotToml)?;
    let saved = check
        .get_ref()
        .iter()
        .find(|(k, _)| k.get_ref().as_ref() == key)
        .and_then(|(_, v)| out.get(v.span()));
    (saved == Some(value)).then_some(out).ok_or(Unset::NotToml)
}

#[cfg(test)]
mod themes_tests;

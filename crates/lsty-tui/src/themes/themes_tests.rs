use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};

use lsty_core::{
    config::Config,
    theme::{Profile, Slot},
};
use ratatui::{buffer::Buffer, layout::Rect};

use super::{Edit as Set, Unset, with_option, write_options};
use crate::{
    deps::Deps,
    model::Model,
    msg::Msg,
    store::quoted,
    test_util::{
        SAMPLE, alone, deps, keys, press, screen, started, workdir,
        workdir_model,
    },
};

fn with_theme(text: &str, name: &str) -> Result<String, Unset> {
    with_option(text, "theme", &quoted(name))
}

fn write_theme(path: &Path, name: &str) -> Result<(), String> {
    let edit = Set {
        key: "theme",
        value: quoted(name),
    };
    write_options(path, &[edit]).map_err(|why| why.to_string())
}

/// A config file and what it reads once `theme` is set to `nord`.
type Edit = (&'static str, &'static str);

const EDITS: &[Edit] = &[
    ("", "theme = \"nord\"\n"),
    ("theme = \"dracula\"\n", "theme = \"nord\"\n"),
    (
        "# mine\ntheme = 'dracula' # dark\nshow_sidebar = false\n",
        "# mine\ntheme = \"nord\" # dark\nshow_sidebar = false\n",
    ),
    (
        "show_sidebar = false\nshow_detail = false",
        "theme = \"nord\"\nshow_sidebar = false\nshow_detail = false",
    ),
    (
        "# mine\n\n[hints]\nnormal = []\n",
        "theme = \"nord\"\n# mine\n\n[hints]\nnormal = []\n",
    ),
    (
        "[hints]\ntheme = \"x\"\n",
        "theme = \"nord\"\n[hints]\ntheme = \"x\"\n",
    ),
    (
        "filters.work = '''\n[work]\n'''\n",
        "theme = \"nord\"\nfilters.work = '''\n[work]\n'''\n",
    ),
    (
        "keys = \"\"\"\n[a]\n\"\"\"\n[hints]\n",
        "theme = \"nord\"\nkeys = \"\"\"\n[a]\n\"\"\"\n[hints]\n",
    ),
    ("theme = 3\n", "theme = \"nord\"\n"),
    ("theme = []\n", "theme = \"nord\"\n"),
    ("theme = [1, {}]\n", "theme = \"nord\"\n"),
    ("a.b = [\n[1],\n]\n", "theme = \"nord\"\na.b = [\n[1],\n]\n"),
];

#[test]
fn the_theme_is_set_and_the_rest_of_the_file_kept() {
    for (before, after) in EDITS {
        assert_eq!(
            with_theme(before, "nord").as_deref(),
            Ok(*after),
            "{before:?}"
        );
    }
}

#[test]
fn a_file_that_is_not_toml_is_not_changed() {
    assert_eq!(with_theme("theme = \n", "nord"), Err(Unset::NotToml));
    assert_eq!(with_theme("[a\n", "nord"), Err(Unset::NotToml));
}

#[test]
fn a_theme_table_is_not_replaced() {
    assert_eq!(with_theme("[theme]\nx = 1\n", "nord"), Err(Unset::Table));
    assert_eq!(with_theme("theme.x = 1\n", "nord"), Err(Unset::Table));
    assert_eq!(with_theme("[[theme]]\nx = 1\n", "nord"), Err(Unset::Table));
    assert_eq!(with_theme("theme = [{}]\n", "nord"), Err(Unset::Table));
}

#[test]
fn a_byte_order_mark_stays_first() {
    assert_eq!(
        with_theme("\u{feff}[hints]\n", "nord").as_deref(),
        Ok("\u{feff}theme = \"nord\"\n[hints]\n")
    );
}

#[test]
fn a_linked_config_is_written_through_the_link() {
    let dir = workdir(SAMPLE);
    let real = dir.path().join("dotfiles").join("lsty.toml");
    let link = dir.path().join("config.toml");
    fs::create_dir(dir.path().join("dotfiles"))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(&real, "show_sidebar = false\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap_or_else(|e| panic!("{e}"));
    let mut model = started(Deps {
        config_file: Some(link.clone()),
        ..deps(dir.path(), alone())
    });
    open(&mut model);
    keys(&mut model, "j<CR>");
    let name = model.deps.config.theme.clone();
    assert!(fs::symlink_metadata(&link).is_ok_and(|m| m.is_symlink()));
    assert_eq!(
        fs::read_to_string(&real).ok(),
        Some(format!("theme = \"{name}\"\nshow_sidebar = false\n"))
    );
    let mode = fs::metadata(&real).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
}

/// A project's config is written where its folder is the project's, also
/// when the file was deleted since launch or the project is a link; it is
/// not when `.lsty` or the file is a link, or the folder is gone, and the
/// status says why. The write goes through folder handles, never a path
/// under the project, so a link swapped in between the check and the write
/// cannot be followed.
#[test]
fn a_project_theme_is_saved_to_its_file_unless_a_link_is_in_the_way() {
    const OLD: &str = "theme = \"dracula\"\n";
    // (what happened to the config, the status)
    let cases = [
        ("", ""),
        ("link out", "is a link or not a folder"),
        ("file link", "is a link or not a file"),
        ("dangling link", "is a link or not a file"),
        ("linked project", ""),
        ("file deleted", ""),
        ("folder deleted", "it cannot be resolved"),
    ];
    for (case, status) in cases {
        let dir = workdir(SAMPLE);
        let away = workdir("");
        let project = dir.path().join(".lsty");
        let real = if case == "link out" {
            away.path()
        } else {
            &project
        };
        fs::create_dir_all(real).unwrap_or_else(|e| panic!("{e}"));
        let file = real.join("config.toml");
        fs::write(&file, OLD).unwrap_or_else(|e| panic!("{e}"));
        let elsewhere = away.path().join("config.toml");
        if case == "file link" {
            fs::write(&elsewhere, OLD).unwrap_or_else(|e| panic!("{e}"));
        }
        let config = Config {
            project_file: Some(project.join("config.toml")),
            ..alone()
        };
        let mut model = started(deps(dir.path(), config));
        spoil(case, [&project, real, &file, &elsewhere])
            .unwrap_or_else(|e| panic!("{e}"));
        open(&mut model);
        keys(&mut model, "j<CR>");
        let name = model.deps.config.theme.clone();
        let text = model.message.text().unwrap_or_default();
        let want = match (status.is_empty(), case) {
            (true, _) => Some(format!("theme = \"{name}\"\n")),
            (false, "link out" | "file link") => Some(OLD.to_owned()),
            (false, _) => None,
        };
        assert_eq!(fs::read_to_string(&file).ok(), want, "{case}");
        assert!(text.ends_with(status), "{case}: {text}");
        let said = format!("theme {name} saved to ");
        let at = text.strip_prefix(&said);
        let kept = at.is_some_and(|at| at.ends_with(".lsty/config.toml"));
        assert_eq!(status.is_empty(), kept, "{case}: {text}");
        assert!(
            status.is_empty() || text.starts_with("can't save"),
            "{text}"
        );
        assert!(!dir.path().join("config.toml").exists());
        links_stay(case, &file, &elsewhere);
    }
}

/// What happens to a project's config after launch.
fn spoil(
    case: &str,
    [project, real, file, other]: [&Path; 4],
) -> io::Result<()> {
    match case {
        "link out" => std::os::unix::fs::symlink(real, project),
        "file link" | "dangling link" => fs::remove_file(file)
            .and_then(|()| std::os::unix::fs::symlink(other, file)),
        "linked project" => project.parent().zip(other.parent()).map_or(
            Ok(()),
            |(dir, away)| {
                let real = away.join("project");
                fs::rename(dir, &real)
                    .and_then(|()| std::os::unix::fs::symlink(real, dir))
            },
        ),
        "file deleted" => fs::remove_file(file),
        "folder deleted" => fs::remove_dir_all(project),
        "" => fs::set_permissions(file, fs::Permissions::from_mode(0o600)),
        _ => Ok(()),
    }
}

/// The links of `case` are still links, and none was written through.
fn links_stay(case: &str, file: &Path, other: &Path) {
    assert!(case != "dangling link" || !other.exists(), "{case}");
    let meta = fs::symlink_metadata(file);
    assert!(!case.ends_with("link") || meta.is_ok_and(|m| m.is_symlink()));
    let mode = |p: &Path| fs::metadata(p).map(|m| m.permissions().mode());
    if case.is_empty() {
        // a file that exists keeps its mode
        assert_eq!(mode(file).ok().map(|m| m & 0o777), Some(0o600));
    }
    if case == "file deleted" {
        // a file made new gets what the umask allows, like any new file
        let plain = file.with_file_name("plain");
        fs::write(&plain, "").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(mode(file).ok(), mode(&plain).ok());
    }
}

#[test]
fn a_name_is_quoted_as_toml() {
    assert_eq!(
        with_theme("", "a\"b\\c").as_deref(),
        Ok("theme = \"a\\\"b\\\\c\"\n")
    );
}

fn open(model: &mut Model) {
    press(model, ":theme");
    keys(model, "<CR>");
}

#[test]
fn enter_with_no_theme_left_keeps_the_popup_open() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    open(&mut model);
    keys(&mut model, "/nothing<CR><CR>");
    assert!(model.choosing.is_some());
    assert!(!dir.path().join("config.toml").exists());
}

#[test]
fn without_a_config_the_theme_lasts_for_the_session() {
    let (dir, mut model) = workdir_model(
        SAMPLE,
        Config {
            no_config: true,
            ..alone()
        },
    );
    open(&mut model);
    keys(&mut model, "j<CR>");
    assert!(model.choosing.is_none());
    let name = model.deps.config.theme.clone();
    assert_eq!(
        model.message.text(),
        Some(format!("theme {name} for this session").as_str())
    );
    assert!(!dir.path().join("config.toml").exists());
}

#[test]
fn a_config_that_is_not_toml_is_left_and_the_failure_shown() {
    let dir = workdir(SAMPLE);
    let file = dir.path().join("config.toml");
    fs::write(&file, "theme = [\n").unwrap_or_else(|e| panic!("{e}"));
    let mut model = started(Deps {
        config_file: Some(file.clone()),
        ..deps(dir.path(), alone())
    });
    open(&mut model);
    keys(&mut model, "j<CR>");
    let want =
        format!("can't save the theme: {}: not valid TOML", file.display());
    assert_eq!(model.message.text(), Some(want.as_str()));
    assert_eq!(
        fs::read_to_string(&file).ok().as_deref(),
        Some("theme = [\n")
    );
}

#[test]
fn the_config_folder_is_made_when_missing() {
    let dir = workdir(SAMPLE);
    let file = dir.path().join("conf").join("lsty").join("config.toml");
    let mut model = started(Deps {
        config_file: Some(file.clone()),
        ..deps(dir.path(), alone())
    });
    open(&mut model);
    keys(&mut model, "j<CR>");
    let name = model.deps.config.theme.clone();
    let want = format!("theme = \"{name}\"\n");
    assert_eq!(fs::read_to_string(&file).ok(), Some(want));
}

#[test]
fn a_cancelled_filter_goes_back_to_the_one_before() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    open(&mut model);
    keys(&mut model, "/nord<CR>/x<Esc><CR>");
    assert_eq!(model.deps.config.theme, "nord");
}

fn loaded(model: &Model, name: &str) -> lsty_core::theme::Theme {
    let deps = &model.deps;
    let no_config = deps.config.no_config;
    let profile = deps.profile;
    lsty_core::theme::load(name, &deps.themes, &deps.cwd, no_config, profile).0
}

/// Opens the `:` line on `:theme ` and steps to the first name.
fn stepped(model: &mut Model) -> lsty_core::theme::Theme {
    let before = model.deps.theme.clone();
    press(model, ":theme ");
    keys(model, "<Tab>");
    before
}

#[test]
fn a_theme_name_stepped_to_on_the_line_shows_at_once() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    let before = stepped(&mut model);
    assert_eq!(model.deps.theme, loaded(&model, "ansi"));
    assert_ne!(model.deps.theme, before);
    keys(&mut model, "<Esc>");
    assert_eq!(model.deps.theme, before);
}

#[test]
fn a_prefix_of_theme_shows_the_stepped_name_at_once() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    press(&mut model, ":th ");
    keys(&mut model, "<Tab>");
    assert_eq!(model.deps.theme, loaded(&model, "ansi"));
}

#[test]
fn the_arrows_move_through_the_names_and_enter_keeps_one() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    stepped(&mut model);
    keys(&mut model, "<Right><Down><Left>");
    let second = "catppuccin-frappe";
    assert_eq!(model.deps.theme, loaded(&model, second));
    keys(&mut model, "<CR>");
    assert!(model.line.is_none());
    assert_eq!(model.deps.config.theme, second);
    assert_eq!(model.deps.theme, loaded(&model, second));
}

#[test]
fn typing_after_a_step_brings_back_the_theme_before() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    let before = stepped(&mut model);
    press(&mut model, "x");
    assert_eq!(model.deps.theme, before);
}

#[test]
fn the_popup_and_the_line_go_back_to_the_same_theme() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    let before = model.deps.theme.clone();
    open(&mut model);
    press(&mut model, "jj");
    assert_ne!(model.deps.theme, before);
    keys(&mut model, "<Esc>");
    assert_eq!(model.deps.theme, before);
    assert!(model.previewed.is_none());
}

#[test]
fn an_unknown_configured_theme_shows_the_first_row_the_popup_selects() {
    let (_dir, mut model) = workdir_model(
        SAMPLE,
        Config {
            theme: "nonesuch".to_owned(),
            ..alone()
        },
    );
    let before = model.deps.theme.clone();
    open(&mut model);
    assert_eq!(model.deps.theme, loaded(&model, "ansi"));
    assert_ne!(model.deps.theme, before);
    keys(&mut model, "<Esc>");
    assert_eq!(model.deps.theme, before);
}

#[test]
fn view_keys_start_from_the_view_that_is_drawn() {
    let config = Config {
        theme: "tokyo-night".into(),
        ..alone()
    };
    let (_dir, mut model) = workdir_model(SAMPLE, config);
    model.update(Msg::Resize(80, 6));
    open(&mut model);
    let at = |model: &Model| model.choosing.as_ref().map(|p| (p.at, p.top));
    let rows = model.theme_rows();
    let (start, _) = at(&model).unwrap_or_default();
    assert!(start >= rows, "opens far down");
    // The view drawn ends on the cursor row.
    let drawn = start + 1 - rows;
    keys(&mut model, "<C-e>");
    assert_eq!(at(&model), Some((start, drawn + 1)), "scrolls down a row");
    keys(&mut model, "H");
    assert_eq!(at(&model), Some((drawn + 1, drawn + 1)), "the top row");
}

#[test]
fn the_cursor_of_the_filter_is_in_the_prompt_of_the_popup() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    model.update(Msg::Resize(60, 24));
    open(&mut model);
    press(&mut model, "/ab");
    assert_eq!(model.cursor_at(), Some((22, 14)));
    press(&mut model, &"x".repeat(70));
    assert_eq!(model.cursor_at(), Some((41, 14)));
}

#[test]
fn only_a_lone_theme_name_from_the_theme_command_is_shown() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    let before = model.deps.theme.clone();
    press(&mut model, ":set ");
    keys(&mut model, "<Tab>");
    assert!(model.previewed.is_none());
    assert_eq!(model.deps.theme, before);
    keys(&mut model, "<Esc>");
    stepped(&mut model);
    assert!(model.previewed.is_some());
    press(&mut model, " x");
    assert_eq!(model.deps.theme, before);
}

#[test]
fn a_config_that_cannot_be_read_is_not_written_over() {
    let dir = workdir(SAMPLE);
    let shown = dir.path().display().to_string();
    assert_eq!(
        write_theme(dir.path(), "nord"),
        Err(format!("{shown}: is a directory"))
    );
}

/// The popup as rows: `S` where a cell has the fill of the selection,
/// `.` where it has none.
fn fills(model: &Model) -> Vec<String> {
    let at = model.themes_box().unwrap_or_default();
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 24));
    model.draw(&mut buf);
    let fill = model.styles.fill(Slot::Selection).bg;
    (at.y..at.y + at.height)
        .map(|y| {
            (at.x..at.x + at.width)
                .map(|x| {
                    if Some(buf[(x, y)].bg) == fill {
                        'S'
                    } else {
                        '.'
                    }
                })
                .collect()
        })
        .collect()
}

#[test]
fn the_selected_name_alone_has_the_fill_of_the_selection() {
    let (_dir, mut model) = workdir_model(SAMPLE, alone());
    model.update(Msg::Resize(60, 24));
    open(&mut model);
    let mut want = vec![".".repeat(26); 7];
    want[2] = format!(".{}.", "S".repeat(24));
    assert_eq!(fills(&model), want);
    press(&mut model, "/zzz");
    assert_eq!(fills(&model), vec![".".repeat(26); 7]);
}

#[test]
fn the_popup_is_as_wide_as_its_longest_name() {
    let (dir, mut model) = workdir_model(SAMPLE, alone());
    let name = "zz-a-very-long-theme-name-x";
    fs::create_dir(dir.path().join("themes"))
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(dir.path().join("themes").join(format!("{name}.toml")), "")
        .unwrap_or_else(|e| panic!("{e}"));
    model.update(Msg::Resize(60, 24));
    open(&mut model);
    assert_eq!(model.themes_box().map(|r| r.width), Some(31));
}

#[test]
fn the_filter_keeps_the_selected_name_and_shows_a_range_only_when_cut() {
    let config = Config {
        theme: "tokyo-night".into(),
        ..alone()
    };
    let (_dir, mut model) = workdir_model(SAMPLE, config);
    model.update(Msg::Resize(60, 24));
    open(&mut model);
    let picker = |m: &Model| {
        m.choosing.as_ref().map(|p| p.selected().map(str::to_owned))
    };
    assert_eq!(picker(&model), Some(Some("tokyo-night".to_owned())));
    press(&mut model, "/ight");
    // Five names hold "ight" and the popup has five rows.
    assert_eq!(picker(&model), Some(Some("tokyo-night".to_owned())));
    let foot = screen(&model, 60, 24)[14].clone();
    assert_eq!(
        foot,
        "│                └ /ight ─────────────────┘                │"
    );
    keys(&mut model, "<BS><BS><BS><BS>");
    let foot = screen(&model, 60, 24)[14].clone();
    assert_eq!(
        foot,
        "│                └ /  9-13 of 15 ─────────┘                │"
    );
}

/// A model at `profile` with the theme file `mine`, 60 wide.
fn with_mine(profile: Profile) -> (tempfile::TempDir, Model) {
    let dir = workdir(SAMPLE);
    let themes = dir.path().join("themes");
    fs::create_dir(&themes).unwrap_or_else(|e| panic!("{e}"));
    fs::write(themes.join("mine.toml"), "").unwrap_or_else(|e| panic!("{e}"));
    let mut model = started(Deps {
        profile,
        ..deps(dir.path(), alone())
    });
    model.update(Msg::Resize(60, 24));
    (dir, model)
}

/// The popup's top row.
fn title(model: &Model) -> String {
    let at = model.themes_box().map_or(0, |r| r.y);
    screen(model, 60, 24)[usize::from(at)].clone()
}

const ALIKE_TITLE: &str = "┌ built-in themes look alike at 16 colours ┐";

#[test]
fn the_popup_says_at_16_colours_that_the_built_in_themes_look_alike() {
    let (_dir, mut model) = with_mine(Profile::Ansi);
    open(&mut model);
    assert!(title(&model).contains(ALIKE_TITLE), "{}", title(&model));
    keys(&mut model, "jkj/mine<CR>");
    assert!(model.deps.theme.from_file());
    assert!(title(&model).contains(ALIKE_TITLE), "{}", title(&model));
}

#[test]
fn the_popup_keeps_its_title_above_16_colours() {
    for profile in [Profile::Ansi256, Profile::TrueColor] {
        let (_dir, mut model) = with_mine(profile);
        open(&mut model);
        assert!(title(&model).contains("┌ Theme ─"), "{}", title(&model));
    }
}

#[test]
fn the_title_is_cut_to_a_narrow_popup() {
    let (_dir, mut model) = with_mine(Profile::Ansi);
    model.update(Msg::Resize(30, 24));
    open(&mut model);
    let at = model.themes_box().map_or(0, |r| r.y);
    let row = screen(&model, 30, 24)[usize::from(at)].clone();
    assert_eq!(row, "┌ built-in themes look alike…┐");
}

#[test]
fn naming_a_theme_at_16_colours_says_when_the_look_stays() {
    let says = |profile, line: &str| {
        let (_dir, mut model) = with_mine(profile);
        press(&mut model, line);
        keys(&mut model, "<CR>");
        model.message.text().map(str::to_owned)
    };
    let alike = Some("built-in themes look alike at 16 colours".to_owned());
    assert_eq!(says(Profile::Ansi, ":theme nord"), alike);
    assert_eq!(says(Profile::Ansi, ":theme mine"), None);
    assert_eq!(says(Profile::Ansi256, ":theme nord"), None);
}

//! `keys.toml` merged over the defaults.

use std::path::Path;

use toml::de::DeValue;

use super::{
    actions::{Action, Mode, action_in},
    defaults::defaults,
    matcher::{Binding, Matcher, starts_with},
    notation::{Stroke, parse_keys},
};
use crate::{
    config::{self, Table, Val, Warning, parse_table, toml_strings},
    errs::{self, Fail, Invalid, Tui},
    fsio,
};

const KEYS_SOURCE: &str = "keys.toml";

/// A key as written and as strokes.
#[derive(Debug)]
struct Written {
    text: String,
    strokes: Vec<Stroke>,
}

/// An action and the keys that want it.
#[derive(Debug)]
struct Claim {
    action: Action,
    keys: Vec<Written>,
    /// Whether the user's file made it, not the defaults.
    user: bool,
}

/// The claims of every mode, in the order of `Mode::ALL`.
type Tables = [Vec<Claim>; Mode::ALL.len()];

/// The key bindings of every mode after merging `keys.toml`.
#[derive(Clone, Debug)]
pub struct Keymap {
    bindings: [Vec<Binding>; Mode::ALL.len()],
}

/// The mode `mode` is no table.
pub(super) fn not_table(mode: Mode) -> Fail {
    Fail::at(format!("[{}]", mode.as_str()), Invalid::ExpectedTable)
}

fn warn(why: impl Into<errs::Msg>) -> Warning {
    Warning::new(KEYS_SOURCE, why)
}

/// What is wrong in the table of `mode`.
pub(super) fn in_mode(mode: Mode, why: impl Into<Fail>) -> Warning {
    warn(Tui::InMode(mode.as_str(), Box::new(why.into())))
}

/// Reads `keys.toml` over the defaults. `leader` is the `leader` option of
/// `config.toml`. A relative `path` is opened from `cwd`. It never fails:
/// each problem becomes a warning.
pub fn load(
    path: &Path,
    cwd: &Path,
    no_config: bool,
    leader: &str,
) -> (Keymap, Vec<Warning>) {
    let read = if no_config {
        Ok(None)
    } else {
        fsio::read_in(cwd, path)
    };
    merge(read, leader)
}

/// The file as read, `None` when there is none, over the defaults.
pub(super) fn merge(
    read: errs::Result<Option<Vec<u8>>>,
    leader: &str,
) -> (Keymap, Vec<Warning>) {
    let mut warnings = Vec::new();
    let stroke = parse_leader(leader, &mut warnings);
    let mut tables = default_claims();
    match read {
        Ok(Some(data)) => match parse_table(&data) {
            Ok(t) => {
                merge_file(t.get_ref(), stroke, &mut tables, &mut warnings);
            }
            Err(why) => warnings.push(warn(why)),
        },
        Ok(None) => {}
        Err(e) => warnings.push(warn(e.said().clone())),
    }
    resolve_all(tables, warnings)
}

fn parse_leader(leader: &str, warnings: &mut Vec<Warning>) -> Stroke {
    if let Ok([one]) = parse_keys(leader, None).as_deref() {
        return *one;
    }
    let why = Tui::NotOneKey(leader.into());
    warnings.push(Warning::config(Fail::at("leader", why)));
    Stroke::char(config::DEFAULT_LEADER)
}

fn default_claims() -> Tables {
    Mode::ALL.map(|mode| {
        defaults(mode)
            .iter()
            .map(|&(action, written)| Claim {
                action,
                user: false,
                keys: written
                    .iter()
                    .filter_map(|&text| {
                        let strokes = parse_keys(text, None).ok()?;
                        Some(Written {
                            text: text.to_owned(),
                            strokes,
                        })
                    })
                    .collect(),
            })
            .collect()
    })
}

/// One thing the file says, with where it starts.
struct Part {
    start: usize,
    what: What,
}

enum What {
    /// A table that is no mode.
    UnknownMode(String),
    /// A mode that is not a table.
    NotTable(Mode),
    Entry(Entry),
}

/// An entry of a mode's table.
struct Entry {
    mode: Mode,
    action: String,
    /// `None` when the value is no list of strings.
    list: Option<Vec<String>>,
}

fn merge_file(
    table: &Table<'_>,
    leader: Stroke,
    tables: &mut Tables,
    warnings: &mut Vec<Warning>,
) {
    let mut parts = Vec::new();
    for (key, value) in table {
        collect(&mut parts, key, value);
    }
    parts.sort_by_key(|p| p.start);
    let mut told = Vec::new();
    for part in &parts {
        match &part.what {
            What::UnknownMode(name) => {
                warnings.push(warn(Tui::UnknownMode(Some(name.clone()))));
            }
            What::NotTable(mode) => {
                warnings.push(warn(not_table(*mode)));
            }
            What::Entry(entry) => {
                if !old_name(&parts, entry, &mut told, warnings) {
                    merge_entry(entry, leader, tables, warnings);
                }
            }
        }
    }
}

/// Adds what the top-level `key` says.
fn collect(parts: &mut Vec<Part>, key: &config::Key<'_>, value: &Val<'_>) {
    let name = key.get_ref().to_string();
    let start = key.span().start;
    let Some(mode) = Mode::from_name(&name) else {
        parts.push(Part {
            start,
            what: What::UnknownMode(name),
        });
        return;
    };
    let DeValue::Table(table) = value.get_ref() else {
        parts.push(Part {
            start,
            what: What::NotTable(mode),
        });
        return;
    };
    for (k, v) in table {
        parts.push(Part {
            start: k.span().start,
            what: What::Entry(Entry {
                mode,
                action: k.get_ref().to_string(),
                list: toml_strings(v.get_ref()),
            }),
        });
    }
}

/// Warns of an entry by an old name, once for each name in `told`, and
/// says whether the file's table also sets the new name, which wins: the
/// entry is then dropped.
fn old_name(
    parts: &[Part],
    entry: &Entry,
    told: &mut Vec<String>,
    warnings: &mut Vec<Warning>,
) -> bool {
    let new = Action::renamed(&entry.action)
        .filter(|_| action_in(entry.mode, &entry.action).is_some());
    let Some(new) = new else { return false };
    if !told.contains(&entry.action) {
        told.push(entry.action.clone());
        let why = Invalid::Renamed(entry.action.clone(), new);
        warnings.push(in_mode(entry.mode, why));
    }
    parts.iter().any(|p| {
        matches!(&p.what, What::Entry(o)
            if o.mode == entry.mode && o.action == new)
    })
}

fn merge_entry(
    entry: &Entry,
    leader: Stroke,
    tables: &mut Tables,
    warnings: &mut Vec<Warning>,
) {
    let mode = entry.mode;
    let Some(action) = action_in(mode, &entry.action) else {
        let why = Tui::UnknownAction(entry.action.clone());
        return warnings.push(in_mode(mode, why));
    };
    let Some(written) = &entry.list else {
        let why =
            Tui::Bound(action.name(), Box::new(Tui::ExpectedKeys.into()));
        return warnings.push(in_mode(mode, why));
    };
    let keys = parse_entry(mode, action, written, leader, warnings);
    if keys.is_empty() && !written.is_empty() {
        return;
    }
    let claims = &mut tables[mode.index()];
    claims.retain(|c| c.action != action);
    claims.push(Claim {
        action,
        keys,
        user: true,
    });
}

fn parse_entry(
    mode: Mode,
    action: Action,
    written: &[String],
    leader: Stroke,
    warnings: &mut Vec<Warning>,
) -> Vec<Written> {
    let mut keys = Vec::new();
    for text in written {
        match parse_key(mode, text, leader) {
            Ok(strokes) => keys.push(Written {
                text: text.clone(),
                strokes,
            }),
            Err(e) => warnings.push(in_mode(
                mode,
                Tui::Bound(action.name(), Box::new(e.into())),
            )),
        }
    }
    keys
}

pub(super) fn parse_key(
    mode: Mode,
    text: &str,
    leader: Stroke,
) -> Result<Vec<Stroke>, Tui> {
    let strokes = parse_keys(text, Some(leader))?;
    if mode.reserves_digits() && starts_with_count(&strokes) {
        return Err(Tui::KeyStartsWithDigit(text.into()));
    }
    Ok(strokes)
}

fn starts_with_count(strokes: &[Stroke]) -> bool {
    strokes
        .first()
        .and_then(|s| s.plain_digit())
        .is_some_and(|d| d != 0)
}

fn resolve_all(
    tables: Tables,
    mut warnings: Vec<Warning>,
) -> (Keymap, Vec<Warning>) {
    let mut keymap = Keymap {
        bindings: Mode::ALL.map(|_| Vec::new()),
    };
    for (mode, mut claims) in Mode::ALL.into_iter().zip(tables) {
        resolve_conflicts(mode, &mut claims, &mut warnings);
        let claimed: Vec<Action> = claims.iter().map(|c| c.action).collect();
        // INSERT comes before COMPLETION in `Mode::ALL`.
        let below: &[Binding] = if mode == Mode::Completion {
            &keymap.bindings[Mode::Insert.index()]
        } else {
            &[]
        };
        let mut bound =
            drop_hidden(mode, &flatten(claims), below, &mut warnings);
        if mode == Mode::Detail {
            let normal = &keymap.bindings[Mode::Normal.index()];
            inherit(&mut bound, &claimed, normal);
        }
        keymap.bindings[mode.index()] = bound;
    }
    (keymap, warnings)
}

/// Takes a key from every earlier claim of it: the later claim wins.
fn resolve_conflicts(
    mode: Mode,
    claims: &mut [Claim],
    warnings: &mut Vec<Warning>,
) {
    for i in 1..claims.len() {
        let (before, rest) = claims.split_at_mut(i);
        let winner = &rest[0];
        for key in &winner.keys {
            for owner in before.iter_mut() {
                warnings.extend(take_key(mode, owner, winner.action, key));
            }
        }
    }
}

/// Whether `text` came to `action` after users could bind it: losing it is
/// no news.
pub(super) fn late(mode: Mode, action: Action, text: &str) -> bool {
    matches!(
        (action, text),
        (
            Action::CyclePriority | Action::CyclePriorityBack,
            "<C-a>" | "<C-x>" | "+" | "-"
        ) | (Action::Accept, "<C-y>")
            | (Action::Close, "<C-e>" | "<C-g>")
            | (Action::FocusNext, "<C-w>w")
            | (Action::FocusPrev, "<C-w>W")
            | (Action::FocusLast, "<C-w>p")
            | (Action::ToggleWindowOnly, "<C-w>o")
            | (Action::SwapVisual, "o" | "O")
            | (Action::ReselectVisual, "gv")
            | (Action::JumpBack, "<C-o>")
            | (Action::Cancel, "<C-g>")
            | (Action::Yank, "Y")
            | (Action::FilterLikeCursor, "*")
            | (Action::InsertBelow, "n")
    ) || (mode == Mode::Visual
        && matches!(
            (action, text),
            (Action::Help, "?" | "<F1>") | (Action::CommandLine, ":")
        ))
}

fn take_key(
    mode: Mode,
    owner: &mut Claim,
    winner: Action,
    key: &Written,
) -> Option<Warning> {
    let len = owner.keys.len();
    let quiet = !owner.user
        && owner.keys.iter().any(|o| {
            o.strokes == key.strokes && late(mode, owner.action, &o.text)
        });
    owner.keys.retain(|o| o.strokes != key.strokes);
    (owner.keys.len() < len && !quiet).then(|| {
        in_mode(
            mode,
            Tui::BoundTwice(
                key.text.clone(),
                owner.action.name(),
                winner.name(),
            ),
        )
    })
}

fn flatten(claims: Vec<Claim>) -> Vec<Binding> {
    let mut bound: Vec<Binding> = Vec::new();
    for claim in claims {
        for key in claim.keys {
            if bound.iter().all(|b| b.strokes != key.strokes) {
                bound.push(Binding {
                    action: claim.action,
                    written: key.text,
                    strokes: key.strokes,
                    user: claim.user,
                });
            }
        }
    }
    bound
}

/// The normal bindings that apply in the detail panel: those of actions it
/// does not claim, unless one of its own keys is the same as theirs or the
/// start of one (or the other way round).
fn inherit(own: &mut Vec<Binding>, claimed: &[Action], normal: &[Binding]) {
    let clash =
        |a: &[Stroke], b: &[Stroke]| a.starts_with(b) || b.starts_with(a);
    let taken: Vec<Binding> = normal
        .iter()
        .filter(|n| !claimed.contains(&n.action))
        .filter(|n| own.iter().all(|o| !clash(&o.strokes, &n.strokes)))
        .cloned()
        .collect();
    own.extend(taken);
}

/// Whether `b` is a late default, which gives way quietly.
fn yields(mode: Mode, b: &Binding) -> bool {
    !b.user && late(mode, b.action, &b.written)
}

/// Whether the key `o` of the layer below hides `b`: it starts it, or is the
/// user's own with the same strokes as a late default.
fn hides(mode: Mode, o: &Binding, b: &Binding) -> bool {
    starts_with(&b.strokes, &o.strokes)
        || (o.user && o.strokes == b.strokes && yields(mode, b))
}

/// Drops each binding that a key of `below`, the layer the mode sits
/// over, starts, then each that starts a longer one that is not dropped.
/// A late default also gives way to the user's own key of `below`, the
/// same length, so a user's rebind of it still reaches that layer.
fn drop_hidden(
    mode: Mode,
    bound: &[Binding],
    below: &[Binding],
    warnings: &mut Vec<Warning>,
) -> Vec<Binding> {
    let under = |b: &Binding| below.iter().find(|o| hides(mode, o, b));
    let mut kept = Vec::new();
    for b in bound {
        let by = under(b).or_else(|| {
            let mut live = bound.iter().filter(|o| under(o).is_none());
            live.find(|o| starts_with(&o.strokes, &b.strokes))
        });
        match by {
            None => kept.push(b.clone()),
            Some(_) if yields(mode, b) => {}
            Some(o) => warnings.push(in_mode(
                mode,
                Tui::HiddenBy(b.written.clone(), o.written.clone()),
            )),
        }
    }
    kept
}

impl Keymap {
    /// The keys of `action` in `mode` as written, in order.
    pub fn keys(&self, mode: Mode, action: Action) -> Vec<&str> {
        self.table(mode)
            .iter()
            .filter(|b| b.action == action)
            .map(|b| b.written.as_str())
            .collect()
    }

    /// Whether a key of the user's own for `mode` is or starts with
    /// `stroke`.
    pub fn users_key(&self, mode: Mode, stroke: Stroke) -> bool {
        let own = |b: &Binding| b.user && b.strokes.first() == Some(&stroke);
        self.table(mode).iter().any(own)
    }

    pub(super) fn table(&self, mode: Mode) -> &[Binding] {
        &self.bindings[mode.index()]
    }

    /// A matcher for `mode`.
    pub fn matcher(&self, mode: Mode) -> Matcher {
        Matcher::new(self.table(mode).to_vec(), mode.has_counts())
    }

    /// A matcher for the bindings of `top` over those of `base`; it takes
    /// no counts.
    pub fn layered(&self, top: Mode, base: Mode) -> Matcher {
        let mut bindings = self.table(top).to_vec();
        bindings.extend_from_slice(self.table(base));
        Matcher::new(bindings, false)
    }
}

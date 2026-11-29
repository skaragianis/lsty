//! `:set`: changes the session's copy of the options.

use std::{collections::BTreeMap, path::PathBuf};

use lsty_core::{
    config::{self, Config, Value},
    errs::{Error, Result, lossy_path},
};

use crate::{
    cmdline::{invalid, usage},
    layout::shown_detail,
    model::Model,
    rows::Shows,
    setform::{self as form, Form, Kind, Op},
    setshow::{number_flags, number_mode, saved, value_text},
    themes::Edit,
};

/// The refusal of a change, naming its first problem.
fn first_problem(problems: &[String]) -> Error {
    invalid(
        "set",
        problems.first().map_or("not accepted", String::as_str),
    )
}

/// What `cfg` is once the word `f` has changed it, or the text of a
/// query.
fn apply(cfg: &Config, f: &Form) -> Result<(Config, Option<String>)> {
    let Some(kind) = form::kind_of(&f.name) else {
        if config::is_option(&f.name) {
            let text = format!("{} cannot be set at run time", f.name);
            return Err(invalid("set", &text));
        }
        let problems = config::set(cfg, &f.name, &Value::Other)
            .err()
            .unwrap_or_default();
        return Err(first_problem(&problems));
    };
    if f.op == Op::Query {
        return Ok((cfg.clone(), Some(value_text(cfg, &f.name))));
    }
    changed(cfg, f, kind)
        .map(|next| (next, None))
        .map_err(|problems| first_problem(&problems))
}

type Changed = Result<Config, Vec<String>>;

fn changed(cfg: &Config, f: &Form, kind: Kind) -> Changed {
    match kind {
        Kind::Flag => change_flag(cfg, f),
        Kind::List => change_list(cfg, f),
        Kind::Value | Kind::Number => {
            change_value(cfg, f, kind == Kind::Number)
        }
    }
}

fn change_flag(cfg: &Config, f: &Form) -> Changed {
    let on = match f.op {
        Op::On => true,
        Op::Off => false,
        Op::Assign | Op::Add | Op::Remove | Op::Query => {
            return flag_value(cfg, f);
        }
    };
    let (nu, rnu) = number_flags(cfg.line_numbers);
    let mode = match f.name.as_str() {
        "nu" => number_mode(on, rnu),
        "rnu" => number_mode(nu, on),
        _ => return config::set(cfg, &f.name, &Value::Bool(on)),
    };
    config::set(cfg, "line_numbers", &Value::Str(mode.as_str().to_owned()))
}

/// A flag given a value: the option decides whether it takes it.
fn flag_value(cfg: &Config, f: &Form) -> Changed {
    if f.name == "nu" || f.name == "rnu" {
        return Err(vec![format!("{}: expected bool", f.name)]);
    }
    config::set(cfg, &f.name, &Value::Str(f.value.clone()))
}

fn change_value(cfg: &Config, f: &Form, number: bool) -> Changed {
    match f.op {
        Op::Assign => config::set(cfg, &f.name, &typed(number, &f.value)),
        Op::Add | Op::Remove => Err(vec![format!("{} is not a list", f.name)]),
        Op::On | Op::Off | Op::Query => {
            Err(vec![format!("{} takes a value", f.name)])
        }
    }
}

/// The value `text` gives: a number for the options that are numbers,
/// when it reads as one.
fn typed(number: bool, text: &str) -> Value {
    if number && let Ok(n) = text.parse::<i64>() {
        return Value::Int(n);
    }
    Value::Str(text.to_owned())
}

fn change_list(cfg: &Config, f: &Form) -> Changed {
    let given: Vec<String> = if f.value.is_empty() {
        Vec::new()
    } else {
        f.value.split(',').map(str::to_owned).collect()
    };
    let now = || cfg.hidden_tasks.iter().map(|h| h.as_str().to_owned());
    let values: Vec<String> = match f.op {
        Op::Assign => given,
        Op::Add => now().chain(given).collect(),
        Op::Remove => now().filter(|value| !given.contains(value)).collect(),
        Op::On | Op::Off | Op::Query => {
            return Err(vec![format!("{} takes a list", f.name)]);
        }
    };
    config::set(cfg, &f.name, &Value::List(values))
}

impl Model {
    /// `:set WORD…`: every word changes the options or asks about one.
    /// Nothing changes when a word is refused. `:set!` also writes the
    /// options it changed to the config file.
    pub(crate) fn set_line(
        &mut self,
        words: &[String],
        write: bool,
    ) -> Result<()> {
        if words.is_empty() {
            return Err(usage(":set needs an option"));
        }
        let forms: Vec<Form> = words.iter().map(|w| form::parse(w)).collect();
        self.deps.config.sort = self.sort;
        let mut cfg = self.deps.config.clone();
        let mut shown = Vec::new();
        for f in &forms {
            let (next, text) = apply(&cfg, f)?;
            cfg = next;
            shown.extend(text);
        }
        let picks = forms
            .iter()
            .any(|f| f.name == "start_filter" && f.op != Op::Query);
        let missing = cfg
            .start_filter
            .as_deref()
            .filter(|_| picks)
            .and_then(|name| self.filter_missing(name));
        if let Some(why) = missing {
            return Err(invalid("set", &why));
        }
        self.sync_shown(&forms);
        self.adopt_config(cfg);
        if picks {
            self.show_start_filter();
        }
        self.message
            .put(Some(shown.join("; ")).filter(|m| !m.is_empty()));
        if write {
            self.write_set(words, &forms);
        }
        Ok(())
    }

    /// Writes the options the words of `:set!` changed, each to the file
    /// that set it, else the home config. Every file is tried; the status
    /// says what was saved and what was not.
    fn write_set(&mut self, words: &[String], forms: &[Form]) {
        let cfg = &self.deps.config;
        let mut groups: BTreeMap<Option<&PathBuf>, Vec<Edit<'_>>> =
            BTreeMap::new();
        for f in forms.iter().filter(|f| f.op != Op::Query) {
            let Some(kind) = form::kind_of(&f.name) else {
                continue;
            };
            let edit = saved(cfg, &f.name, kind);
            let group =
                groups.entry(cfg.project_files.get(edit.0)).or_default();
            if !group.iter().any(|e| e.0 == edit.0) {
                group.push(edit);
            }
        }
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        for (at, edits) in &groups {
            let keys: Vec<_> = edits.iter().map(|e| e.0).collect();
            let keys = keys.join(",");
            match self.save_config(edits, *at) {
                None => {}
                Some(Ok(path)) => {
                    done.push(format!(
                        "saved {keys} to {}",
                        lossy_path(&path)
                    ));
                }
                Some(Err(why)) => {
                    failed.push(format!("can't save {keys}: {why}"));
                }
            }
        }
        let words = words.join(" ");
        if !failed.is_empty() {
            done.extend(failed);
            self.alert(done.join("; "));
        } else if !done.is_empty() {
            self.message.say(format!("{words} saved"));
        } else if !groups.is_empty() {
            self.message.say(format!("{words} for this session"));
        }
    }

    /// Makes the options held say what the screen shows for an option a
    /// word sets, so that adopting the new options applies it even when
    /// it is the same as the options held.
    fn sync_shown(&mut self, forms: &[Form]) {
        for f in forms.iter().filter(|f| f.op != Op::Query) {
            match f.name.as_str() {
                "show_sidebar" => {
                    self.deps.config.show_sidebar = self.sidebar_on;
                }
                "show_detail" => {
                    self.deps.config.show_detail = self.detail.is_some();
                }
                _ => {}
            }
        }
    }

    /// Brings the detail panel in line with the options that changed from
    /// `was`.
    fn adopt_detail(&mut self, was: &Config) {
        let now = &self.deps.config;
        if now.show_detail != was.show_detail {
            self.detail = shown_detail(now);
        } else if now.detail_position != was.detail_position {
            self.detail = self.detail.and(Some(now.detail_position));
        }
    }

    /// Makes `cfg` the options of the session and brings the views in
    /// line with what changed.
    fn adopt_config(&mut self, cfg: Config) {
        let was = std::mem::replace(&mut self.deps.config, cfg);
        self.adopt_detail(&was);
        let now = &self.deps.config;
        if now.show_sidebar != was.show_sidebar {
            self.sidebar_on = now.show_sidebar;
            self.overlay = false;
        }
        let hidden = now.hidden_tasks != was.hidden_tasks;
        if hidden {
            self.shows = Shows::new(now);
        }
        let ordered = now.sort != was.sort;
        if ordered {
            self.sort = now.sort;
        }
        let derive = now.claim_stale_after != was.claim_stale_after;
        let days = now.upcoming_days != was.upcoming_days;
        let names = now.show_ids != was.show_ids;
        if derive {
            self.derive_again();
        } else if hidden {
            self.refresh();
        } else if days || ordered {
            self.reshow();
        } else if names {
            self.rebuild_rows();
        }
        self.relayout();
    }
}

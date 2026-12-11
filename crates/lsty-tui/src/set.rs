//! `:set`: changes the session's copy of the options.

use lsty_core::{
    config::{self, Config, Value},
    errs::{Clause, Error, Fail, Failed, Invalid, Result, Screen, Tui},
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
fn first_problem(problems: Vec<Fail>) -> Error {
    let first = problems.into_iter().next();
    invalid("set", first.unwrap_or_else(|| Tui::NotAccepted.into()))
}

/// What `cfg` is once the word `f` has changed it, or the text of a
/// query.
fn apply(cfg: &Config, f: &Form) -> Result<(Config, Option<String>)> {
    let Some(kind) = form::kind_of(&f.name) else {
        if config::is_option(&f.name) {
            let failed = Tui::NotAtRunTime(f.name.clone()).into();
            return Err(invalid("set", failed));
        }
        let problems = config::set(cfg, &f.name, &Value::Other)
            .err()
            .unwrap_or_default();
        return Err(first_problem(problems));
    };
    if f.op == Op::Query {
        return Ok((cfg.clone(), Some(value_text(cfg, &f.name))));
    }
    changed(cfg, f, kind)
        .map(|next| (next, None))
        .map_err(first_problem)
}

type Changed = Result<Config, Vec<Fail>>;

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
        return Err(vec![Fail::at(&f.name, Invalid::ExpectedBool)]);
    }
    config::set(cfg, &f.name, &Value::Str(f.value.clone()))
}

fn change_value(cfg: &Config, f: &Form, number: bool) -> Changed {
    match f.op {
        Op::Assign => config::set(cfg, &f.name, &typed(number, &f.value)),
        Op::Add | Op::Remove => {
            Err(vec![Tui::NotAList(f.name.clone()).into()])
        }
        Op::On | Op::Off | Op::Query => {
            Err(vec![Tui::TakesAValue(f.name.clone()).into()])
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
            return Err(vec![Tui::TakesAList(f.name.clone()).into()]);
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
            return Err(usage(Tui::SetNeedsOption));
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
            return Err(invalid("set", why));
        }
        self.sync_shown(&forms);
        self.adopt_config(cfg);
        if picks {
            self.show_start_filter();
        }
        let shown = shown
            .into_iter()
            .map(|t| Clause::Screen(Screen::Value(t)).into());
        self.message.put(shown.collect(), false);
        if write {
            self.write_set(words, &forms);
        }
        Ok(())
    }

    /// Writes the options the words of `:set!` changed to the project
    /// config of the todo file when one applies, else the home config; the
    /// status says where, or what could not be saved.
    fn write_set(&mut self, words: &[String], forms: &[Form]) {
        let cfg = &self.deps.config;
        let mut edits: Vec<Edit<'_>> = Vec::new();
        for f in forms.iter().filter(|f| f.op != Op::Query) {
            let Some(kind) = form::kind_of(&f.name) else {
                continue;
            };
            let edit = saved(cfg, &f.name, kind);
            if !edits.iter().any(|e| e.key == edit.key) {
                edits.push(edit);
            }
        }
        if edits.is_empty() {
            return;
        }
        let words = words.join(" ");
        match self.save_config(&edits) {
            None => self.message.say(Clause::Screen(Screen::Set(words, None))),
            Some(Ok(path)) => {
                let path = Some(path);
                self.message.say(Clause::Screen(Screen::Set(words, path)));
            }
            Some(Err(why)) => {
                let keys: Vec<_> = edits.iter().map(|e| e.key).collect();
                let failed = Failed::Save(keys.join(","));
                let failed = Screen::Failed(failed, why);
                self.alert(Clause::Screen(failed));
            }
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
        if now.hidden_tasks != was.hidden_tasks {
            self.shows = Shows::new(now);
        }
        if now.sort != was.sort {
            self.sort = now.sort;
        }
        self.redo_rows(&was);
        self.relayout();
    }

    /// Derives or draws the rows again as far as what changed from `was`
    /// asks.
    fn redo_rows(&mut self, was: &Config) {
        let now = &self.deps.config;
        let derive = now.claim_stale_after != was.claim_stale_after;
        let hidden = now.hidden_tasks != was.hidden_tasks;
        let reshow =
            now.upcoming_days != was.upcoming_days || now.sort != was.sort;
        let names = now.show_ids != was.show_ids;
        if derive {
            self.derive_again();
        } else if hidden {
            self.refresh();
        } else if reshow {
            self.reshow();
        } else if names {
            self.rebuild_rows();
        }
    }
}

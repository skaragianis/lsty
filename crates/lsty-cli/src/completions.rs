//! `lsty completions SHELL`: a short script that hands the line to
//! `lsty completions complete -- ALIAS WORD… CURRENT` and offers what comes
//! back, so the rules of the command line live here and not in each shell.
//!
//! The answer is one candidate per line, `word` or `word<TAB>description`;
//! a first line `:files` asks the shell for file names. Whatever the line
//! does not name, nothing is offered: a failing lookup is silence.

use std::{ffi::OsString, io, path::Path};

use lsty_core::{
    errs::{Error, Result, quote},
    list::SortField,
};

use crate::{
    commands::{Bare, COMMAND, COMMANDS},
    env::Env,
    output::Output,
    parse::{CONFIG_SHORT, Opt, Parsed, Scope, Takes, needs, parse, too_many},
    tty::ColorMode,
};

/// The word of `completions` that asks for candidates.
const ASK: &str = "complete";

/// The line that asks the shell for file names, then the text of the word
/// in front of the name.
const FILES: &str = ":files";

type Rows = Vec<Vec<u8>>;

/// The option of a `--name` that takes the next word.
fn valued(token: &str) -> Option<Opt> {
    let opt = Opt::from_name(token.strip_prefix("--")?)?;
    (opt.takes() == Takes::Value).then_some(opt)
}

/// The words a value can be, for the options that have a fixed set.
fn values(opt: Opt) -> Option<Vec<String>> {
    if opt == Opt::Sort {
        Some(SortField::NAMES.map(String::from).to_vec())
    } else if opt == Opt::Pri {
        Some(('A'..='Z').map(String::from).collect())
    } else if opt == Opt::Color {
        Some(ColorMode::ALL.map(|m| m.as_str().into()).to_vec())
    } else {
        None
    }
}

/// The words of a line of shell text, one level of quotes removed.
fn split(text: &str) -> Vec<String> {
    let (mut words, mut word, mut quote, mut live) =
        (Vec::new(), String::new(), None, false);
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => (quote, live) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if std::mem::take(&mut live) {
                    words.push(std::mem::take(&mut word));
                }
            }
            (None, c) => {
                word.push(c);
                live = true;
            }
        }
    }
    if live {
        words.push(word);
    }
    words
}

/// A word of the line without the quotes around it.
fn unquote(word: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&q| word.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(word)
}

/// `~` and `~/…` the way the shell would have written them.
fn tilde(env: &Env<'_>, path: &str) -> String {
    let home = env.home.as_deref().and_then(Path::to_str);
    match (path.strip_prefix('~'), home) {
        (Some(rest), Some(home))
            if rest.is_empty() || rest.starts_with('/') =>
        {
            format!("{home}{rest}")
        }
        _ => path.to_owned(),
    }
}

/// The lines `lsty ARGS` prints, run in this process; nothing when it
/// fails.
fn run_lines(env: &Env<'_>, args: &[String]) -> Rows {
    let (mut stdout, mut stderr) = (Vec::new(), io::sink());
    let sub = Env {
        args: args.iter().map(OsString::from).collect(),
        stdin: &mut io::empty(),
        stdout: &mut stdout,
        stderr: &mut stderr,
        vars: env.vars,
        cwd: env.cwd.clone(),
        home: env.home.clone(),
        is_tty: [false; 3],
        now: env.now,
        zone: env.zone.clone(),
        version: env.version,
        run_editor: env.run_editor,
        open_path: env.open_path,
        run_pager: env.run_pager,
        watch: env.watch,
        run_tui: None,
    };
    if crate::run(sub) != 0 {
        return Rows::new();
    }
    stdout
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// The names of the projects or contexts (`list` is the command that lists
/// them) of the file the line would use.
fn names_of(env: &Env<'_>, line: &Parsed, list: &str) -> Rows {
    let mut args = Vec::new();
    let mut pass = |flag: &str, value: &str| {
        args.extend([flag.to_owned(), tilde(env, value)]);
    };
    if let Some(file) = line.opts.first(Opt::File) {
        pass("--file", file);
    }
    if let Some(config) = &line.config {
        pass(&format!("-{CONFIG_SHORT}"), config);
    }
    if line.opts.has(Opt::NoConfig) {
        args.push("--no-config".to_owned());
    }
    args.push(list.to_owned());
    run_lines(env, &args)
}

/// A row for each word, with `pre` in front.
fn rows(pre: &str, words: impl IntoIterator<Item = String>) -> Rows {
    words
        .into_iter()
        .map(|w| format!("{pre}{w}").into_bytes())
        .collect()
}

/// A row for each name, with its sentence.
fn described<'a>(names: impl IntoIterator<Item = (String, &'a str)>) -> Rows {
    let row = |(name, about): (String, &str)| format!("{name}\t{about}");
    names.into_iter().map(|n| row(n).into_bytes()).collect()
}

/// The line before the cursor as the parser reads it: what the alias
/// stands for, then the words typed.
fn line_tokens(alias: &str, before: &[String]) -> Vec<String> {
    let aliased = split(alias).into_iter().skip_while(|w| w.contains('='));
    let typed = before.iter().map(|w| unquote(w).into());
    let mut tokens: Vec<String> = Vec::new();
    for word in aliased.skip(1).chain(typed) {
        // a shell that breaks a word at `=` hands the `=` on as a word
        let attached = tokens.last().is_some_and(|t| valued(t).is_some());
        if word != "=" || !attached {
            tokens.push(word);
        }
    }
    // `command` hides the command after it; the options before the
    // command word are the same
    while let Some((n, c)) = (1..=tokens.len())
        .find_map(|n| Some((n, parse(&tokens[..n]).0.command?)))
        && c.name == COMMAND
    {
        tokens.remove(n - 1);
    }
    tokens
}

/// What the word under the cursor is the value of: a file when the parser
/// takes it for the config file of todo.sh, else the option before it.
/// With the text in front of the value (`--sort=`, `-d`) and the value.
fn value_of<'a>(
    current: &'a str,
    tokens: &[String],
    line: &Parsed,
) -> (Option<Opt>, &'a str, &'a str) {
    let (stem, rest) = current.split_once('=').unwrap_or(("", current));
    if let Some(opt) = valued(stem) {
        return (Some(opt), &current[..=stem.len()], rest);
    }
    let with = [tokens, &[current.to_owned()]].concat();
    let config = parse(&with)
        .0
        .config
        .filter(|f| line.config.as_ref() != Some(f));
    if let Some(pre) = config.and_then(|f| current.strip_suffix(&f)) {
        return (Some(Opt::File), pre, current);
    }
    let prev = tokens.last().and_then(|t| valued(t));
    (prev, "", current)
}

/// The options the line takes.
fn options(line: &Parsed) -> Rows {
    let takes = |o: &Opt| match line.command {
        Some(c) => c.takes(*o),
        None => matches!(o.scope(), Scope::Always),
    };
    let mut named: Vec<_> = Opt::ALL
        .iter()
        .filter(|o| takes(o))
        .map(|o| (format!("--{}", o.name()), o.about()))
        .collect();
    if line.command.is_none() {
        named.push((format!("-{CONFIG_SHORT}"), CONFIG_ABOUT));
    }
    described(named)
}

/// What to offer for `words`: the line before the cursor, and the word
/// under it last. `alias` is what the shell has the first word stand for.
fn offers(env: &Env<'_>, alias: &str, words: &[String]) -> Rows {
    let Some((current, before)) = words.split_last() else {
        return Rows::new();
    };
    let tokens = line_tokens(alias, before);
    let line = parse(&tokens).0;
    let (opt, pre, rest) = value_of(current, &tokens, &line);
    if opt == Some(Opt::File) {
        return vec![format!("{FILES}\t{pre}").into()];
    }
    if let Some(words) = opt.and_then(values) {
        return rows(pre, words);
    }
    let list = match rest.chars().next() {
        Some('+') => Some("listproj"),
        Some('@') => Some("listcon"),
        _ => None,
    };
    if let Some(list) = list {
        let found = names_of(env, &line, list);
        return found
            .into_iter()
            .map(|n| [pre.as_bytes(), &n].concat())
            .collect();
    }
    match line.command {
        _ if opt.is_some() => Rows::new(),
        _ if current.starts_with('-') => options(&line),
        None => {
            described(COMMANDS.iter().flat_map(|c| {
                c.names().map(|name| (name.to_owned(), c.about))
            }))
        }
        Some(_) => Rows::new(),
    }
}

/// What `-d` does.
const CONFIG_ABOUT: &str = "use this config file of todo.sh";

const BASH: &str = r#"_lsty() {
    local cur=${COMP_WORDS[COMP_CWORD]} n=$COMP_CWORD pre= als= w q
    if [[ $cur == = ]]; then
        cur= pre=${COMP_WORDS[n-1]}=
        ((n--))
    elif [[ ${COMP_WORDS[n-1]} == = ]]; then
        pre=${COMP_WORDS[n-2]}=
        ((n -= 2))
    fi
    ((BASH_VERSINFO[0] > 3)) && als=${BASH_ALIASES[${COMP_WORDS[0]}]}
    while IFS=$'\t' read -r w x; do
        if [[ $w == :files ]]; then
            compopt -o filenames 2>/dev/null
            x=${x#"$pre"}
            while IFS= read -r w; do [[ -n $x && -d $w ]] && { w+=/; compopt -o nospace 2>/dev/null; }; COMPREPLY+=("$x$w"); done < <(compgen -f -- "${cur#"$x"}")
        elif [[ $w == "$pre$cur"* ]]; then
            printf -v q %q "${w#"$pre"}"
            COMPREPLY+=("$q")
        fi
    done < <(lsty completions complete -- "$als" "${COMP_WORDS[@]:1:n-1}" "$pre$cur" 2>/dev/null)
}
complete -F _lsty lsty"#;

const ZSH: &str = r#"#compdef lsty

_lsty() {
    local -a offers
    offers=(${(f)"$(lsty completions complete -- "$aliases[$words[1]]" "${(@Q)words[2,CURRENT-1]}" "$words[CURRENT]" 2>/dev/null)"})
    compset -P '--[^=]#='
    if [[ $offers[1] == :files* ]]; then
        compset -P "${offers[1]#*$'\t'}"
        _files
        return
    fi
    offers=("${(@)${(@)${(@)offers#$IPREFIX}//\\/\\\\}//:/\\:}")
    offers=("${(@)offers/$'\t'/:}")
    _describe -t offers lsty offers
}

if [[ $funcstack[1] == _lsty ]]; then
    _lsty "$@"
else
    compdef _lsty lsty
fi"#;

const FISH: &str = r#"complete -c lsty -f
function __lsty_offers
    set -l o (lsty completions complete -- "" (commandline -opc)[2..] (commandline -ct) 2>/dev/null)
    set -l p (string match -r -g "^:files\t(.*)" -- $o[1]); or begin; string join \n -- $o; return; end
    __fish_complete_path (string sub -s (math (string length -- "$p") + 1) -- (commandline -ct)) | string replace -r '^' -- "$p"
end
complete -c lsty -a '(__lsty_offers)'"#;

/// The stubs of the shells.
const SHELLS: [(&str, &str); 3] =
    [("bash", BASH), ("zsh", ZSH), ("fish", FISH)];

/// `lsty completions SHELL`, and the question the stubs ask.
pub(crate) fn completions(bare: &mut Bare<'_, '_>) -> Result<Output> {
    if let [ask, alias, words @ ..] = bare.parsed.args.as_slice()
        && ask == ASK
    {
        return Ok(Output {
            lines: offers(bare.env, alias, words),
            ..Output::default()
        });
    }
    let [shell] = bare.parsed.args.as_slice() else {
        return Err(if bare.parsed.args.is_empty() {
            needs()
        } else {
            too_many()
        });
    };
    let names = SHELLS.map(|s| s.0);
    let Some((_, stub)) = SHELLS.iter().find(|s| s.0 == shell) else {
        let message =
            format!("{} is not one of {}", quote(shell), names.join(", "));
        return Err(Error::invalid_named(message, shell, &names));
    };
    Ok(Output::lines(stub.lines()))
}

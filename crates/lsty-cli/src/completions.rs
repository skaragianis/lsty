//! `lsty completions SHELL`: the completion script of a shell, built from
//! the command table, so it cannot drift from what the commands take.
//! Projects and contexts are completed live from `listproj` and
//! `listcon`; task references are not completed.

use lsty_core::{
    errs::{Error, Result, quote},
    list::SortField,
};

use crate::{
    commands::{Bare, COMMANDS},
    output::Output,
    parse::{CONFIG_SHORT, Opt, Scope, Takes, needs, too_many},
    tty::ColorMode,
};

/// What follows an option name.
enum Values {
    /// Free text or a reference: nothing to offer.
    Free,
    /// One of these words.
    Words(Vec<String>),
    /// A file name.
    Files,
}

fn values(opt: Opt) -> Values {
    if opt == Opt::Sort {
        Values::Words(SortField::NAMES.map(String::from).to_vec())
    } else if opt == Opt::Pri {
        Values::Words(('A'..='Z').map(String::from).collect())
    } else if opt == Opt::Color {
        Values::Words(ColorMode::ALL.map(|m| m.as_str().into()).to_vec())
    } else if opt == Opt::File {
        Values::Files
    } else {
        Values::Free
    }
}

fn dashed(opt: Opt) -> String {
    format!("--{}", opt.name())
}

fn dashed_words<'a>(opts: impl IntoIterator<Item = &'a Opt>) -> String {
    let words: Vec<_> = opts.into_iter().map(|&o| dashed(o)).collect();
    words.join(" ")
}

/// The options every command takes.
fn global() -> Vec<Opt> {
    let always = |o: &Opt| matches!(o.scope(), Scope::Always);
    Opt::ALL.iter().copied().filter(always).collect()
}

/// The options that take the next word.
fn valued() -> Vec<Opt> {
    let valued = |o: &Opt| o.takes() == Takes::Value;
    Opt::ALL.iter().copied().filter(valued).collect()
}

/// The names (with aliases) of the commands that take the same options.
struct Group {
    opts: Vec<Opt>,
    names: Vec<&'static str>,
}

fn groups() -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for c in &COMMANDS {
        let opts: Vec<Opt> =
            Opt::ALL.iter().copied().filter(|&o| c.takes(o)).collect();
        match groups.iter_mut().find(|g| g.opts == opts) {
            Some(g) => g.names.extend(c.names()),
            None => groups.push(Group {
                opts,
                names: c.names().collect(),
            }),
        }
    }
    groups
}

/// Every command name and alias with the sentence of its command.
fn names() -> Vec<(&'static str, &'static str)> {
    let rows = COMMANDS.iter();
    rows.flat_map(|c| c.names().map(|name| (name, c.about)))
        .collect()
}

/// Inside single quotes of a POSIX shell.
fn sh(text: &str) -> String {
    text.replace('\'', "'\\''")
}

/// Inside single quotes of fish.
fn fish_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Inside the brackets of an `_arguments` spec.
fn zsh_text(text: &str) -> String {
    sh(&text.replace('[', "\\[").replace(']', "\\]"))
}

/// The words the scripts read off the line and hand on to `lsty`.
const PASSED_VALUE: Opt = Opt::File;
const PASSED_FLAG: Opt = Opt::NoConfig;

/// The lines of a block of script text; `@VALUED@` stands for the options
/// that take the next word (and `-d`), `@FILE@`, `@FLAG@` and `@D@` for
/// the ones the lookups of projects and contexts pass on. `sep` joins
/// the words of a list.
fn fill(text: &str, sep: &str) -> Vec<String> {
    let d = format!("-{CONFIG_SHORT}");
    let valued: Vec<_> = valued().into_iter().map(dashed).collect();
    let text = text
        .replace("@VALUED@", &[valued.join(sep), d.clone()].join(sep))
        .replace("@FILE@", &dashed(PASSED_VALUE))
        .replace("@FLAG@", &dashed(PASSED_FLAG))
        .replace("@DL@", &CONFIG_SHORT.to_string())
        .replace("@D@", &d);
    text.lines().map(str::to_owned).collect()
}

const BASH_HEAD: &str = r#"_lsty_offer() {
    local w q
    while IFS= read -r w; do
        [[ $w == "$cur"* ]] || continue
        [[ $1 == -f ]] && q=$w || printf -v q %q "$w"
        COMPREPLY+=("$q")
    done
}

_lsty() {
    local cur=${COMP_WORDS[COMP_CWORD]} cmd= opts i n w v list
    local prev=${COMP_WORDS[COMP_CWORD-1]}
    local -a words g
    [[ $cur == = ]] && cur=
    [[ $prev == = ]] && prev=${COMP_WORDS[COMP_CWORD-2]}
    ((BASH_VERSINFO[0] > 3)) &&
        read -ra words <<< "${BASH_ALIASES[${COMP_WORDS[0]}]}"
    while [[ ${words[0]} == *=* ]]; do words=("${words[@]:1}"); done
    words=("${words[@]:1}")
    n=${#words[@]}
    words+=("${COMP_WORDS[@]:1:COMP_CWORD-1}")
    for ((i = 0; i < ${#words[@]}; i++)); do
        w=${words[i]}
        [[ -n $cmd && $cmd != command && $w == @D@* ]] && continue
        case $w in
        @VALUED@)
            [[ ${words[i+1]} == = ]] && ((i++))
            case $w in @FILE@|@D@)
                v=${words[i+1]#[\"\']}
                v=${v%[\"\']}
                g+=("$w" "${v/#\~/$HOME}") ;;
            esac
            ((i++)) ;;
        @FILE@=*|@D@?*|@FLAG@) g+=("$w") ;;
        -*|=) ;;
        *) ((i >= n)) || [[ $w != *[\"\']* ]] || continue
            [[ -z $cmd || $cmd == command ]] && cmd=$w ;;
        esac
    done
    case $cur in
    +*) list=listproj ;;
    @*) list=listcon ;;
    esac
    if [[ -n $list ]]; then
        _lsty_offer < <(lsty "${g[@]}" $list 2>/dev/null)
        return
    fi
    case $prev in"#;

const BASH_MIDDLE: &str = r"    esac
    if [[ $cur != -* ]]; then
        [[ -z $cmd || $cmd == command ]] || return
        _lsty_offer < <(printf '%s\n' NAMES)
        return
    fi
    if [[ -z $cmd ]]; then
        opts='GLOBAL'
    else
        case $cmd in";

const BASH_TAIL: &str = r"        esac
    fi
    _lsty_offer < <(printf '%s\n' $opts)
}
complete -F _lsty lsty";

fn bash() -> Vec<String> {
    let mut out = fill(BASH_HEAD, "|");
    let (mut free, mut files) = (Vec::new(), vec![format!("-{CONFIG_SHORT}")]);
    for opt in valued() {
        let name = dashed(opt);
        match values(opt) {
            Values::Words(words) => out.push(format!(
                "    {name}) _lsty_offer < <(printf '%s\\n' {}); return ;;",
                words.join(" ")
            )),
            Values::Files => files.push(name),
            Values::Free => free.push(name),
        }
    }
    out.push(format!(
        "    {}) compopt -o filenames 2>/dev/null; _lsty_offer -f < <(compgen -f -- \"$cur\"); return ;;",
        files.join("|")
    ));
    out.push(format!("    {}) return ;;", free.join("|")));
    let names: Vec<_> = names().iter().map(|n| n.0).collect();
    let middle = BASH_MIDDLE
        .replace("GLOBAL", &dashed_words(&global()))
        .replace("NAMES", &names.join(" "));
    out.extend(middle.lines().map(str::to_owned));
    for g in groups() {
        out.push(format!("        {})", g.names.join("|")));
        out.push(format!("            opts='{}' ;;", dashed_words(&g.opts)));
    }
    out.extend(BASH_TAIL.lines().map(str::to_owned));
    out
}

const FISH_HEAD: &str = r#"complete -c lsty -f
function __lsty_scan
    set -g __lsty_cmd
    set -g __lsty_g
    set -l words (commandline -opc)
    set -e words[1]
    set -l i 1
    while test $i -le (count $words)
        set -l w $words[$i]
        if test -n "$__lsty_cmd" -a "$__lsty_cmd" != command; and string match -q -- '@D@*' $w
            set i (math $i + 1)
            continue
        end
        switch $w
        case @VALUED@
            switch $w
            case @FILE@ @D@
                set -l file $words[(math $i + 1)]
                set -ga __lsty_g $w (string replace -r -- '^~' $HOME $file)
            end
            set i (math $i + 1)
        case '@FILE@=*' '@D@*' @FLAG@
            set -ga __lsty_g $w
        case '-*'
        case '*'
            if test -z "$__lsty_cmd" -o "$__lsty_cmd" = command
                set __lsty_cmd $w
            end
        end
        set i (math $i + 1)
    end
end
function __lsty_words
    __lsty_scan
    switch (commandline -ct)
    case '+*'
        lsty $__lsty_g listproj 2>/dev/null
    case '@*'
        lsty $__lsty_g listcon 2>/dev/null
    end
end
complete -c lsty -a '(__lsty_words)'
complete -c lsty -s @DL@ -r -F -d 'use this config file of todo.sh'"#;

/// The `complete` line of an option: where it applies, and what follows.
fn fish_option(opt: Opt) -> String {
    let mut parts = vec!["complete -c lsty".to_owned()];
    let takers: Vec<_> = COMMANDS.iter().filter(|c| c.takes(opt)).collect();
    if takers.len() < COMMANDS.len() {
        let names: Vec<_> = takers.iter().flat_map(|c| c.names()).collect();
        parts.push(format!(
            "-n '__lsty_scan; contains -- \"$__lsty_cmd\" {}'",
            names.join(" ")
        ));
    }
    parts.push(format!("-l {}", opt.name()));
    if opt.takes() == Takes::Value {
        parts.push(match values(opt) {
            Values::Files => "-r -F".to_owned(),
            Values::Words(w) => format!("-x -a '{}'", w.join(" ")),
            Values::Free => "-r -a '(__lsty_words)'".to_owned(),
        });
    }
    parts.push(format!("-d '{}'", fish_text(opt.about())));
    parts.join(" ")
}

fn fish() -> Vec<String> {
    let mut out = fill(FISH_HEAD, " ");
    for (name, about) in names() {
        out.push(format!(
            "complete -c lsty -n '__lsty_scan; contains -- \"$__lsty_cmd\" \"\" command' -a '{name}' -d '{}'",
            fish_text(about)
        ));
    }
    out.extend(Opt::ALL.iter().copied().map(fish_option));
    out
}

const ZSH_HEAD: &str = r#"#compdef lsty

_lsty_words() {
    local list
    case $PREFIX in
    +*) list=listproj ;;
    @*) list=listcon ;;
    *) return ;;
    esac
    compadd -- ${(f)"$(lsty "${_lsty_g[@]}" $list 2>/dev/null)"}
}

_lsty() {
    local context state state_descr line i
    typeset -A opt_args
    local -a _lsty_g aw
    local -a cmds=("#;

const ZSH_COMMANDS: &str = r"        '1: :->command' \
        '*:: :->args'
    case $state in
    command) _describe -t commands command cmds ;;
    args)
        aw=(${(z)aliases[$service]})
        aw=(x ${(Q)aw[2,-1]} ${(Q)${words[2,CURRENT-1]:#@D@*}})
        for ((i = 2; i <= $#aw; i++)); do
            case $aw[i] in
            @FILE@|@D@) _lsty_g+=($aw[i] ${aw[i+1]/#\~/$HOME}); ((i++)) ;;
            @FILE@=*|@D@?*|@FLAG@) _lsty_g+=($aw[i]) ;;
            esac
        done
        (( $+opt_args[@FILE@] )) &&
            _lsty_g+=(@FILE@ ${${(Q)opt_args[@FILE@]}/#\~/$HOME})
        (( $+opt_args[@D@] )) &&
            _lsty_g+=(@D@ ${${(Q)opt_args[@D@]}/#\~/$HOME})
        (( $+opt_args[@FLAG@] )) && _lsty_g+=(@FLAG@)
        if [[ $words[1] == command ]]; then
            (( CURRENT > 2 )) || { _describe -t commands command cmds; return }
            shift words
            (( CURRENT-- ))
        fi
        case $words[1] in";

const ZSH_TAIL: &str = r#"        esac ;;
    esac
}

if [[ $funcstack[1] == _lsty ]]; then
    _lsty "$@"
else
    compdef _lsty lsty
fi"#;

/// The `_arguments` spec of an option.
fn zsh_spec(opt: Opt) -> String {
    let about = zsh_text(opt.about());
    let name = dashed(opt);
    if opt.takes() != Takes::Value {
        return format!("'{name}[{about}]'");
    }
    let action = match values(opt) {
        Values::Free => "_lsty_words".into(),
        Values::Files => "_files".into(),
        Values::Words(w) => format!("({})", w.join(" ")),
    };
    format!("'{name}=[{about}]:{}:{action}'", opt.tail().trim())
}

fn zsh() -> Vec<String> {
    let mut out = fill(ZSH_HEAD, "|");
    for (name, about) in names() {
        out.push(format!("        '{name}:{}'", sh(about)));
    }
    out.extend(["    )".to_owned(), "    _arguments -C \\".into()]);
    out.extend(
        global()
            .into_iter()
            .map(|o| format!("        {} \\", zsh_spec(o))),
    );
    out.push(format!(
        "        '-{CONFIG_SHORT}+[use this config file of todo.sh]:FILE:_files' \\"
    ));
    out.extend(fill(ZSH_COMMANDS, "|"));
    for g in groups() {
        out.push(format!("        {})", g.names.join("|")));
        out.push("            _arguments \\".into());
        let specs = g.opts.iter().map(|&o| zsh_spec(o));
        out.extend(specs.map(|s| format!("                {s} \\")));
        out.push("                '*: :_lsty_words' ;;".into());
    }
    out.extend(ZSH_TAIL.lines().map(str::to_owned));
    out
}

/// The script of a shell.
type Script = fn() -> Vec<String>;

/// The shells and their scripts.
const SHELLS: [(&str, Script); 3] =
    [("bash", bash), ("zsh", zsh), ("fish", fish)];

/// `lsty completions SHELL`.
pub(crate) fn completions(bare: &mut Bare<'_, '_>) -> Result<Output> {
    let [shell] = bare.parsed.args.as_slice() else {
        return Err(if bare.parsed.args.is_empty() {
            needs()
        } else {
            too_many()
        });
    };
    let names = SHELLS.map(|s| s.0);
    let Some((_, script)) = SHELLS.iter().find(|s| s.0 == shell) else {
        let message =
            format!("{} is not one of {}", quote(shell), names.join(", "));
        return Err(Error::invalid_named(message, shell, &names));
    };
    Ok(Output::lines(script()))
}

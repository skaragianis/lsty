//! `lsty completions SHELL`: a short script that hands the line to
//! `lsty completions complete -- ALIAS WORD… CURRENT` (bash: `complete-line
//! -- ALIAS LINE`) and offers what comes back, so the rules of the command
//! line live here and not in each shell.
//!
//! The answer is one candidate per line, `word` or `word<TAB>description`;
//! a first line `:files` asks the shell for file names. Whatever the line
//! does not name, nothing is offered: a failing lookup is silence.

use std::{io, path::Path};

use lsty_core::{
    errs::{Error, Invalid, Result},
    list::SortField,
    query::{split_sigil, write_escaped},
    todotxt::{Kind, argument_of, sigil},
};

use crate::{
    commands::{self, Bare, COMMAND, COMMANDS},
    dispatch,
    env::Env,
    output::Output,
    parse::{CONFIG_SHORT, Last, Opt, Parsed, Scope, needs, parse, too_many},
    read,
    tty::ColorMode,
};

/// The word of `completions` that asks for candidates: the question of fish,
/// which matches and ranks the rows itself.
const ASK: &str = "complete";
/// The question that carries the line itself, for a shell that breaks the
/// words of the line at more than blanks.
const ASK_LINE: &str = "complete-line";

/// The same question, for a shell that matches the rows itself: they are
/// not kept by the word under the cursor.
const ASK_TEXT: &str = "complete-text";

/// The line that asks the shell for file names, then the text of the word
/// in front of the name.
const FILES: &str = ":files";

type Rows = Vec<Vec<u8>>;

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

/// What a backslash inside double quotes escapes.
const ESC: &str = "$`\"\\\n";

/// The words of a line of shell text, one level of quotes and backslashes
/// removed, and the word still open at its end, if any. A backslash
/// escapes any character outside quotes, but inside double quotes only
/// those that `"` leaves special, and not at all inside single quotes;
/// inside `$'…'` the escapes bash decodes are decoded, and `$"` is `"`;
/// a backslash and newline vanish outside single quotes. A
/// `~` the shell would expand, at the start of a word or after the `=` of
/// `NAME=`, becomes `home`.
fn lex(text: &str, home: Option<&str>) -> (Vec<Tok>, Option<Tok>) {
    let (mut words, mut open) = (Vec::new(), None::<String>);
    let (mut quote, mut escaped, mut mark, mut cut) =
        (None, false, None, None);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let rest = chars.as_str();
        let skip = continued(quote, escaped, c, rest);
        let bare = (quote, escaped, c) == (None, false, '~');
        let (at, fresh) =
            (open.as_ref().map_or(0, String::len), open.is_none());
        mark =
            mark.or_else(|| (bare && tilde_ends(rest)).then_some((at, fresh)));
        let kept;
        (quote, escaped, kept) = match (quote, escaped, c) {
            _ if skip => {
                chars.next();
                continue;
            }
            (None, false, c) if c.is_whitespace() => {
                words.extend(
                    open.take()
                        .map(|w| expand(home, w, mark.take(), cut.take())),
                );
                continue;
            }
            (Some('"'), true, c) if !ESC.contains(c) => {
                open.get_or_insert_default().push('\\');
                (quote, false, Some(c))
            }
            (None | Some('"'), false, '\\') => (quote, true, None),
            (Some('$'), _, c) | (None, false, c @ '$') => {
                let (quote, kept, used) = dollar(quote, c, rest);
                chars = rest[used..].chars();
                (quote, false, kept)
            }
            (None, false, '"' | '\'') => (Some(c), false, None),
            (Some(q), false, c) if c == q => (None, false, None),
            (_, _, c) => (quote, false, Some(c)),
        };
        let word = open.get_or_insert_default();
        word.extend(kept);
        let quoted = (quote, escaped) != (None, false);
        cut = cut.or_else(|| quoted.then_some(word.len()));
    }
    (words, open.map(|w| expand(home, w, mark, cut)))
}

/// What a `$` that may open `$'…'`, or a character inside it, does to the
/// quote: the quote after it, the character the word gains, and how many
/// characters after it were read as well.
fn dollar(
    quote: Option<char>,
    c: char,
    rest: &str,
) -> (Option<char>, Option<char>, usize) {
    match (quote, c, ansi(rest)) {
        (None, ..) if rest.starts_with('\'') => (Some('$'), None, 1),
        (None, ..) if rest.starts_with('"') => (None, None, 0),
        (Some(_), '\\', Some((c, used))) => (quote, Some(c), used),
        (Some(_), '\'', _) => (None, None, 0),
        _ => (quote, Some(c), 0),
    }
}

/// The escapes of `$'…'` a name plausibly holds; others stay as written.
const ANSI: [(char, char); 13] = [
    ('a', '\x07'),
    ('b', '\x08'),
    ('e', '\x1b'),
    ('E', '\x1b'),
    ('f', '\x0c'),
    ('n', '\n'),
    ('r', '\r'),
    ('t', '\t'),
    ('v', '\x0b'),
    ('\\', '\\'),
    ('\'', '\''),
    ('"', '"'),
    ('?', '?'),
];

/// The character the escape in `rest` stands for in `$'…'`, and the bytes it
/// read: a letter above, or `\x` and one or two hex digits of an ASCII
/// character other than NUL.
fn ansi(rest: &str) -> Option<(char, usize)> {
    let hex = rest.strip_prefix('x').map_or(0, |h| {
        h.bytes().take(2).take_while(u8::is_ascii_hexdigit).count()
    });
    if hex > 0 {
        let byte = u8::from_str_radix(&rest[1..=hex], 16).ok();
        return Some((
            char::from(byte.filter(|b| (1..0x80).contains(b))?),
            hex + 1,
        ));
    }
    let c = rest.chars().next()?;
    ANSI.iter().find(|e| e.0 == c).map(|e| (e.1, c.len_utf8()))
}

/// Whether `c` and the next character are a backslash and newline the
/// shell drops: not inside single quotes or `$'…'`, and not itself escaped.
fn continued(quote: Option<char>, escaped: bool, c: char, rest: &str) -> bool {
    let next = rest.chars().next();
    let verbatim = matches!(quote, Some('\'' | '$'));
    (verbatim, escaped, c, next) == (false, false, '\\', Some('\n'))
}

/// Whether a `~` is a whole tilde prefix: what follows it, past any
/// dropped continuation, is nothing, a `/` or a blank.
fn tilde_ends(rest: &str) -> bool {
    let next = rest.trim_start_matches("\\\n").chars().next();
    next.is_none_or(|n| n == '/' || n.is_whitespace())
}

/// A word of shell text, and the variable it sets when it is `NAME=…`.
#[derive(Default)]
struct Tok {
    word: String,
    var: Option<Var>,
}

/// `word` with its `~` at `mark` (the offset of the first unquoted `~` that
/// ends the word or is followed by `/`, and whether it began the word)
/// written out, when it starts the word or the value of a `NAME=`; `cut`
/// is where its first quote or backslash began.
fn expand(
    home: Option<&str>,
    word: String,
    mark: Option<(usize, bool)>,
    cut: Option<usize>,
) -> Tok {
    let plain = cut.unwrap_or(usize::MAX);
    let name = assignment(&word, plain).map(|(k, _)| k.len());
    let word = match mark {
        Some((at, fresh)) if fresh || name.is_some_and(|n| n + 1 == at) => {
            format!("{}{}", &word[..at], tilde(home, &word[at..]))
        }
        _ => word,
    };
    let var = name.map(|n| Var {
        name: word[..n].to_owned(),
        value: word[n + 1..].to_owned(),
    });
    Tok { word, var }
}

/// `NAME` and the value of a word that is `NAME=value`, its name and `=`
/// within the first `plain` characters.
fn assignment(word: &str, plain: usize) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    (name.len() < plain).then_some(())?;
    let mut chars = name.chars();
    chars.next().filter(|c| c.is_alphabetic() || *c == '_')?;
    chars
        .all(|c| c.is_alphanumeric() || c == '_')
        .then_some((name, value))
}

/// `~` and `~/…` the way the shell would have written them.
fn tilde(home: Option<&str>, word: &str) -> String {
    match (word.strip_prefix('~'), home) {
        (Some(rest), Some(home))
            if rest.is_empty() || rest.starts_with('/') =>
        {
            format!("{home}{rest}")
        }
        _ => word.to_owned(),
    }
}

/// The rows for the projects or contexts that `lsprj` or `lsc` lists, as the
/// file the line would use holds them, read in this process with the
/// variables of the line on top of the environment's; none when the file
/// cannot be read. A name that lsty takes in no argument is left out.
fn names_of(
    env: &Env<'_>,
    line: &Line,
    kind: Kind,
    rows: impl FnOnce(&[&str]) -> Rows,
) -> Rows {
    let Line { parsed: line, set } = line;
    let args = line.list_words().into_iter().map(Into::into).collect();
    let (mut stdout, mut stderr) = (io::sink(), io::sink());
    let vars = |name: &str| {
        let set = set.iter().rfind(|v| v.name == name);
        set.map(|v| v.value.as_str().into())
            .or_else(|| (env.vars)(name))
    };
    let sub = Env {
        args,
        stdin: &mut io::empty(),
        stdout: &mut stdout,
        stderr: &mut stderr,
        vars: &vars,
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
    let listed = commands::find("lsprj").and_then(|command| {
        let listed = dispatch::with_list(sub, command, |call| {
            Ok(Output {
                lines: read::listed_names(call, kind, |names| {
                    rows(&names.filter_map(argument_of).collect::<Vec<_>>())
                })?,
                ..Output::default()
            })
        });
        listed.ok()
    });
    listed.map_or_default(|o| o.lines)
}

/// A row for each name, with its sentence.
fn described<'a>(names: impl IntoIterator<Item = (String, &'a str)>) -> Rows {
    let row = |(name, about): (String, &str)| format!("{name}\t{about}");
    names.into_iter().map(|n| row(n).into_bytes()).collect()
}

/// A variable the shell sets for one command: `NAME=value`.
#[derive(Clone)]
struct Var {
    name: String,
    value: String,
}

/// A line as the parser reads it, with the variables its alias sets.
struct Line {
    parsed: Parsed,
    set: Vec<Var>,
}

/// The line as the parser reads it: what the alias stands for, then the
/// words typed before the cursor and the word under it. The alias's
/// leading `NAME=value` words are the variables of the line, their values
/// taken as written.
fn read_line(
    home: Option<&str>,
    alias: &str,
    before: &[String],
    current: &str,
) -> Line {
    let (words, open) = lex(alias, home);
    let aliased: Vec<Tok> = words.into_iter().chain(open).collect();
    // the words that run the program, `command lsty` or `env NAME=x lsty`,
    // are not its arguments
    let lead =
        |t: &Tok| t.var.is_some() || t.word == "command" || t.word == "env";
    let set: Vec<Var> = aliased
        .iter()
        .take_while(|t| lead(t))
        .filter_map(|t| t.var.clone())
        .collect();
    let typed = before.iter().cloned();
    let program = aliased.into_iter().skip_while(lead);
    let rest = program.skip(1).map(|t| t.word);
    let mut tokens: Vec<String> = rest.chain(typed).collect();
    tokens.push(current.to_owned());
    Line {
        parsed: parse(&tokens).0,
        set,
    }
}

/// What the word under the cursor is, by the parser's reading of the line.
enum Word<'a> {
    /// A file name, after the text that is not part of it.
    Files(&'a str),
    /// One of the words a value can be, each after the text in front.
    Fixed(Vec<String>, &'a str),
    /// Projects or contexts, after the text in front.
    Name(Named<'a>),
    Flag,
    /// The commands; `false` leaves out `command`.
    Command(bool),
    Text,
}

/// Where a project or context is named.
#[derive(Clone, Copy)]
struct Named<'a> {
    kind: Kind,
    /// The text of the word in front of the name.
    pre: &'a str,
    /// What is typed of the name, after its sigil.
    typed: &'a str,
    /// The word is a term of a filter, not a word of a task's text.
    term: bool,
}

impl Named<'_> {
    /// Whether the word has to write `name`, one that a task holds, in
    /// quotes: a filter reads only these two marks as more than the name.
    fn quotes(&self, name: &str) -> bool {
        self.term && name.bytes().any(|b| matches!(b, b'|' | b'"'))
    }

    /// Whether a quote hides one of `names` in fish, which shows no name that
    /// only holds what is typed beside one that starts with it.
    fn hides(&self, names: &[&str]) -> bool {
        self.typed.starts_with(|c| c != '"')
            && names
                .iter()
                .any(|name| name.starts_with(self.typed) && self.quotes(name))
    }
}

/// Reads the word under the cursor from what the parser made of it: the
/// value of an option or of `-d` (a file), else a name, an option, a
/// command or text.
fn word<'a>(current: &'a str, line: &Parsed) -> Word<'a> {
    match line.last {
        Last::Flag | Last::Opt(..) if past_first_word(current, line) => {
            Word::Text
        }
        Last::Opt(opt, n) if line.command.is_none_or(|c| c.takes(opt)) => {
            value(current, opt, n)
        }
        Last::Config(n) => Word::Files(&current[..n]),
        Last::Flag => Word::Flag,
        Last::Word => after_word(current, line),
        Last::Text | Last::Opt(..) => Word::Text,
    }
}

/// Whether the line is past a first word that is no command, or no built-in
/// after `command`: lsty refuses it. A lone `-` is a word.
fn past_first_word(current: &str, line: &Parsed) -> bool {
    line.command.is_none_or(|c| c.name == COMMAND)
        && line.args.len() > usize::from(current == "-")
}

/// The word that is the value of the option `opt`, after its first `n`
/// bytes of text that are not part of it.
fn value(current: &str, opt: Opt, n: usize) -> Word<'_> {
    let (pre, rest) = current.split_at(n);
    match (opt, values(opt)) {
        (Opt::File, _) => Word::Files(pre),
        (_, Some(words)) => Word::Fixed(words, pre),
        _ => name(pre, rest, opt == Opt::Filter).unwrap_or(Word::Text),
    }
}

/// A plain word: a command, text or a name, by how many words are before.
fn after_word<'a>(current: &'a str, line: &Parsed) -> Word<'a> {
    match (line.command, line.args.len()) {
        (None, 1) | (Some(_), 0) => Word::Command(true),
        // after `command` only a built-in other than itself, then nothing
        (Some(c), 1) if c.name == COMMAND => Word::Command(false),
        (Some(c), _) if c.name != COMMAND => {
            name("", current, c.takes(Opt::Filter)).unwrap_or(Word::Text)
        }
        _ => Word::Text,
    }
}

/// A project or context, when `rest` starts like one, after `pre`.
fn name<'a>(pre: &'a str, rest: &'a str, term: bool) -> Option<Word<'a>> {
    let (kind, typed) = split_sigil(rest)?;
    Some(Word::Name(Named {
        kind,
        pre,
        typed,
        term,
    }))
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

/// The words that name the projects or contexts of the file: a term of a
/// filter as the filter spells it, a word of a text as the task holds it.
fn name_rows(env: &Env<'_>, line: &Line, named: Named<'_>, ask: &str) -> Rows {
    let Named {
        kind, pre, typed, ..
    } = named;
    names_of(env, line, kind, |names| {
        // when fish would hide a name, all that start with what is typed are
        // offered in quotes, and only they
        let alike = ask == ASK && named.hides(names);
        let row = |name: &&str| {
            let mut row = String::with_capacity(pre.len() + name.len() + 8);
            row.push_str(pre);
            row.push_str(sigil(kind));
            let spelled = row.len();
            if alike || named.quotes(name) {
                row.push('"');
                write_escaped(&mut row, name);
                row.push('"');
            } else {
                row.push_str(name);
            }
            let kept = name.starts_with(typed)
                || !alike
                    && (ask != ASK_LINE || row[spelled..].starts_with(typed));
            kept.then(|| row.into_bytes())
        };
        names.iter().filter_map(row).collect()
    })
}

/// What to offer for the word under the cursor, the last of `line`, to the
/// question `ask`.
fn offers(env: &Env<'_>, line: &Line, current: &str, ask: &str) -> Rows {
    let mut rows = match word(current, &line.parsed) {
        Word::Files(pre) => return vec![format!("{FILES}\t{pre}").into()],
        Word::Fixed(words, pre) => {
            words.iter().map(|w| format!("{pre}{w}").into()).collect()
        }
        Word::Name(named) => return name_rows(env, line, named, ask),
        Word::Flag => options(&line.parsed),
        Word::Command(all) => {
            let rows = COMMANDS.iter().filter(|c| all || c.name != COMMAND);
            described(rows.flat_map(|c| {
                c.names().map(|name| (name.to_owned(), c.about))
            }))
        }
        Word::Text => Rows::new(),
    };
    if ask == ASK_LINE {
        rows.retain(|r| r.starts_with(current.as_bytes()));
    }
    rows
}

/// What `-d` does.
const CONFIG_ABOUT: &str = "use this config file of todo.sh";

const BASH: &str = r#"_lsty() {
    local line=${COMP_LINE:0:COMP_POINT} cur=$2 als= w x o= r v b pre y files=
    pre=${line%"$cur"} pre=${pre##*[[:space:]]}
    [[ $pre == *\\\$[\"\']* ]] || pre=${pre//\$[\"\']}
    pre=${pre//[\\\"\']}
    # the quote the word under the cursor is in, `$` for `$'`
    y=${line%"$cur"}
    [[ $y != *\$\' ]] || o=\$
    [[ -n $o || $y != *[\"\'] ]] || o=${y: -1}
    ((BASH_VERSINFO[0] > 3)) && als=${BASH_ALIASES[$1]}
    while IFS=$'\t' read -r w x; do
        if [[ $w == :files ]]; then
            files=1
            compopt -o filenames 2>/dev/null
            y=${pre#"$x"} x=${x:${#pre}}
            while IFS= read -r w; do [[ -n $x && -d $w ]] && { w+=/; compopt -o nospace 2>/dev/null; }; COMPREPLY+=("$x${w#"$y"}"); done < <(compgen -f -- "$y${cur#"$x"}")
        else
            # readline replaces the word from where it starts, no sooner
            [[ $w == "$pre"* ]] || continue
            w=${w#"$pre"}
            # backslashes are doubled by cutting at each one: a replacement
            # that holds two is not read alike by every bash
            if [[ $o == [\"\$] ]]; then
                v= b='\'
                while [[ $w == *"$b"* ]]; do v+=${w%%"$b"*}$b$b w=${w#*"$b"}; done
                w=$v$w
            fi
            case $o in
                '"') w=${w//\"/\\\"} w=${w//\$/\\\$} w=${w//\`/\\\`} w=${w//\!/\"\\!\"} ;;
                \') w=${w//\'/\'\\\'\'} ;;
                \$) w=${w//\'/\\\'} ;;
                *) printf -v w %q "$w" ;;
            esac
            # readline leaves a quote open after a word that ends with one
            r=${o/\$/\'}
            [[ -z $o || $w != *"$r" ]] || w+=$r
            COMPREPLY+=("$w")
        fi
    done < <(lsty completions complete-line -- "$als" "$line" 2>/dev/null)
    # rows that agree on less than the word would cut it short: an empty one
    # makes readline leave it
    [[ -n $files ]] || ((${#COMPREPLY[@]} < 2)) && return
    for w in "${COMPREPLY[@]}"; do
        [[ $w == "$cur"* ]] || { COMPREPLY+=(""); return; }
    done
}
complete -F _lsty lsty"#;

const ZSH: &str = r#"#compdef lsty

_lsty() {
    local -a offers typed
    local w
    for w in "${(@)words[1,CURRENT]}"; do
        [[ $w == \$\'* ]] && { [[ ${(Q)w} == $w ]] && w+=\'; w=${(qq)${(Q)w}} }
        typed+=("$w")
    done
    offers=(${(f)"$(lsty completions complete-text -- "$aliases[$words[1]]" "${(j: :)typed}" 2>/dev/null)"})
    if [[ $offers[1] == :files* ]]; then
        compset -P "${offers[1]#*$'\t'}"
        _files
        return
    fi
    compset -P '--[^=]#='
    offers=("${(@)offers#$IPREFIX}")
    local -a quoted
    # a name in the filter's quotes is matched by what is inside them
    quoted=("${(@M)offers:#[+@]\"*\"}")
    offers=("${(@)offers:#[+@]\"*\"}")
    offers=("${(@)${(@)offers//\\/\\\\}//:/\\:}")
    offers=("${(@)offers/$'\t'/:}")
    _describe -t offers lsty offers
    # -P goes on the line as it stands, -s is quoted for where the cursor is
    if [[ -n $quoted ]] && compset -P '[+@]'; then
        local q='"'
        local -a expl
        [[ $compstate[quote] == \' ]] || q='\"'
        _description offers expl lsty
        # what several names start with leaves out the quote: the word stays as
        # it is, and the names are listed
        compadd "$expl[@]" -d quoted -P $q -s '"' -- "${(@)${(@)quoted#?\"}%\"}" &&
            ((compstate[nmatches] > 1)) &&
            [[ $compstate[insert] == *unambiguous ]] && compstate[insert]=
    fi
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
    __fish_complete_path (string sub -s (math (string length -- "$p") + 1) -- (commandline -ct) | string replace -a = '\=') | string replace -r '^' -- "$p"
end
complete -c lsty -a '(__lsty_offers)'"#;

/// The stubs of the shells.
const SHELLS: [(&str, &str); 3] =
    [("bash", BASH), ("zsh", ZSH), ("fish", FISH)];

/// The rows for the question a stub asks, or `None` when `args` ask for a
/// script. A line the shell broke only at blanks is lexed here, and the
/// rows kept are the ones that start with the word under the cursor as it
/// stands once the quotes are gone.
fn answer(env: &Env<'_>, args: &[String]) -> Option<Rows> {
    let home = env.home.as_deref().and_then(Path::to_str);
    match args {
        [ask, alias, before @ .., current] if ask == ASK => {
            // the stub took the quotes off, so a quoted `~` cannot be told
            // from a bare one: every `~` is expanded
            let typed: Vec<String> =
                before.iter().map(|w| tilde(home, w)).collect();
            let current = lex(current, home).1.unwrap_or_default().word;
            let line = read_line(home, alias, &typed, &current);
            Some(offers(env, &line, &current, ask))
        }
        [ask, _] if ask == ASK => Some(Rows::new()),
        [ask, alias, line] if [ASK_LINE, ASK_TEXT].contains(&ask.as_str()) => {
            let (before, open) = lex(line, home);
            let before: Vec<String> =
                before.into_iter().skip(1).map(|t| t.word).collect();
            let current = open.unwrap_or_default().word;
            let line = read_line(home, alias, &before, &current);
            Some(offers(env, &line, &current, ask))
        }
        _ => None,
    }
}

/// The stub of the shell `args` names.
fn script(args: &[String]) -> Result<Output> {
    let [shell] = args else {
        return Err(if args.is_empty() { needs() } else { too_many() });
    };
    let names = SHELLS.map(|s| s.0);
    let Some((_, stub)) = SHELLS.iter().find(|s| s.0 == shell) else {
        let all = names.iter().map(|&n| n.into()).collect();
        let failed = Invalid::NotOneOf(shell.into(), all);
        return Err(Error::invalid_named(failed, shell, &names));
    };
    Ok(Output::lines(stub.lines()))
}

/// `lsty completions SHELL`, and the question the stubs ask.
pub(crate) fn completions(bare: &mut Bare<'_, '_>) -> Result<Output> {
    let args = &bare.parsed.args;
    answer(bare.env, args).map_or_else(
        || script(args),
        |lines| {
            Ok(Output {
                lines,
                ..Output::default()
            })
        },
    )
}

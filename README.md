<!-- markdownlint-disable MD033 MD041 -->

<div align="center">

<img src="https://raw.githubusercontent.com/skaragianis/lsty/main/assets/logo.svg" alt="lsty logo" width="96">

# lsty

[![CI](https://github.com/skaragianis/lsty/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/skaragianis/lsty/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/lsty)](https://crates.io/crates/lsty)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](https://github.com/skaragianis/lsty/blob/main/LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.100%2B-orange)](https://github.com/skaragianis/lsty/blob/main/rust-toolchain.toml)
[![CodeScene Average Code Health](https://codescene.io/projects/87415/status-badges/average-code-health)](https://codescene.io/projects/87415)

Terminal lists for Humans and Agents.

</div>

![lsty navigating, adding, filtering, and completing tasks while an agent works](https://raw.githubusercontent.com/skaragianis/lsty/main/assets/demo.gif)

lsty is a Vim-inspired [todo.txt](http://todotxt.org/) TUI and
[todo.sh](https://github.com/todotxt/todo.txt-cli)-inspired CLI, with extensions
for safe concurrent use by humans, scripts, and LLM agents.

## Why lsty

- Plain text you can read, diff, and commit. Other todo.txt apps open the same
  file format
- Multiple lsty processes can write the same list at once without risk of
  losing changes
- Agents and humans share one queue. Agents claim tasks and ask the human with
  `@human` tasks, while you watch and steer from the TUI
- Regularly fuzzed, stress tested, performance, compatibility, and mutation
  tested
- One binary, nothing running in the background

## Problems solved

- Personal todo list and per-project todo lists
- Software factory single source of truth, with file and web links
- Tracking agent cycle time for your definition of done

## Features in brief

- Safe concurrent lsty access, with locking, atomic writes, and file watching
- Watch agents work in "real-time"
- todo.txt extensions including ids, won't do, duration, dependencies, and more
- Configurable key bindings, themes, and starting filter
- Priorities, projects, contexts, dependencies, recurrence, dates, and links
- Extensive filtering with and (a space), or (`|`) and not (`-`)
- Auto-completion of commands, filters, projects, and contexts
- Nesting of projects and contexts with `.` or `/`
- A CLI for listing, adding, editing, waiting on, and completing tasks
- JSON output for scripts and agents. Retry-safe commands
- Task claiming (start and stop) for coordinating work. Stale indicator
- Clipboard support (OSC 52 for SSH), and optional mouse support

## Limitation

lsty is suited to engineers running local agentic loops, and those who want to
manage todos in the terminal. Todo files should not be accessed between
computers or from non-local file systems. This is an intentional constraint so
that lsty can be _just text files™_. See [Syncing](#syncing) for more.

## Installation

lsty supports Linux and macOS. Windows users might consider WSL. The TUI
requires an interactive terminal. Most CLI commands work without one.

### Homebrew

On macOS or Linux:

```sh
brew install skaragianis/lsty/lsty
```

Homebrew also installs the bash, zsh, and fish completions.

### From crates.io

With Rust 1.100 or newer (`rustup update`):

```sh
cargo install lsty --locked
```

### Prebuilt binaries

[Releases](https://github.com/skaragianis/lsty/releases) has archives for Linux
(x86_64 and aarch64, statically linked) and macOS (Intel and Apple Silicon),
with `SHA256SUMS`.

### Build from source

Install [Rust](https://rustup.rs/), [just](https://just.systems) and Git, then
run:

```sh
git clone https://github.com/skaragianis/lsty.git
cd lsty
just install
lsty --version
```

The repository pins Rust 1.100.1 in `rust-toolchain.toml`. With rustup installed
Cargo uses that toolchain automatically. `just install` puts `lsty` in
`~/.cargo/bin`, which rustup adds to your `PATH`.

### Shell completions

`lsty completions SHELL` prints a completion script for bash, zsh or fish. It
completes commands, options, the values of `--sort`, `--pri` and `--color`, and
projects and contexts for words starting with `+` or `@`. Add one line to your
shell's startup file:

```sh
eval "$(lsty completions bash)"            # ~/.bashrc
source <(lsty completions zsh)             # ~/.zshrc, after compinit
lsty completions fish | source             # ~/.config/fish/config.fish
```

## Quick start

```sh
touch todo.txt
```

### Agents

lsty includes instructions for agents. Add this to your `AGENTS.md`:

```markdown
Tasks are managed by lsty. Run `lsty help --agent` and follow it.
```

Then watch it work from the TUI. A typical agent interaction:

```sh
export LSTY_OWNER=agent-3f2a                 # one name per agent run
lsty next --start --json --filter -@human    # claim the next ready task
lsty add --blocks id:w9tc '@human Pick the licence +lsty'  # ask the human
lsty wait id:k2m8 --timeout 0                # wait for the human's answer
lsty show id:k2m8 --json                     # done? if not, wait again
lsty start id:w9tc --json                    # claim it again once answered
lsty do id:w9tc --json                       # finish the claimed task
```

The ids are examples; `next` and `add` print the real ones. `--blocks` makes
`id:w9tc` wait for the new `@human` task, which stops the claim, and
`--filter -@human` keeps agents off that task. `wait` returns when the
`id:k2m8` task changes (`--timeout 0`: no limit); `start` claims `id:w9tc`
again.

### Humans 😉

```sh
lsty # launches the TUI
```

Some default keys in normal mode:

| Key                                 | Action                      |
| ----------------------------------- | --------------------------- |
| `k` / `j`, or `Up` / `Down`         | Go up / down                |
| `K` / `J`, or `Alt-Up` / `Alt-Down` | Move task up / down         |
| `-` / `+`, or `Ctrl-x` / `Ctrl-a`   | Lower / raise the priority  |
| `gg` / `G`                          | Go to the first / last task |
| `O`                                 | Add a task above the cursor |
| `n` / `o`                           | Add a task below the cursor |
| `x`                                 | Complete or reopen          |
| `u` / `Ctrl-r`                      | Undo / redo                 |
| `t`                                 | Start or stop the task      |
| `T`                                 | Mark won't do               |
| `dd` or `Del`                       | Delete the task             |
| `gx`                                | Open the task's links       |
| `PageDown` / `PageUp`               | Move down / up a page       |
| `?`                                 | Show keys and commands      |
| `:archive`                          | Move done tasks to done.txt |
| `q`                                 | Quit                        |

Press `?` for every key binding and `:` command. `:help TEXT` opens it filtered.

In VISUAL mode `:` opens the line with `'<,'>`, and the command runs on the
selected tasks only.

`gx` opens the links of the task under the cursor: its `file:` tags and any web
address (`https://...`, `ftp://...`, any scheme). If the opener fails, the
address is copied to the clipboard.

Text between backticks is literal and not interpreted as a project, context,
tag, or link.

A task you decide not to do is marked done with the tag `wontdo:true`, and the
TUI shows it with `✗`. A recurring task is marked with `↻`.

Task changes are written as you make them. After quitting, try the CLI against
the same list:

```sh
lsty add 'Try the CLI +personal' --human
lsty ls
lsty do 1 --human
lsty ls --json
```

`1` is a task's line number, not a permanent identifier. `--human` explicitly
marks a mutation as yours, including when run without an interactive terminal.
Most task management CLI commands are available in the TUI `:` command-line
mode.

## Files and configuration

### The file

Plain todo.txt. lsty's extensions are ordinary `key:value` tags, so other
todo.txt apps can read the same file:

```text
(A) 2026-10-07 Publish the release +lsty @agent dep:r7kx id:w9tc
(B) 2026-10-07 Check the install steps +lsty @agent started:2026-10-07T0912Z owner:agent-3f2a id:r7kx
2026-10-07 Water the plants +personal @home due:2026-10-09 rec:1w id:p2mt
```

`id:` names a task and `dep:` makes it wait for another. `started:` and
`owner:` are a claim; `ended:` is added when the task is done, and `stop`
removes the claim. `t:` hides a task until a date, `rec:` repeats it when
completed, and `wontdo:true` marks one you won't do.

### Choosing a todo file

Use `lsty PATH` for the TUI or `--file PATH` for CLI commands. Otherwise lsty
checks these sources in order:

1. `TODO_FILE` environment variable.
2. An existing `todo.txt` in the current directory or a parent, stopping at the
   nearest Git root, your home directory, or the filesystem root.
3. `TODO_DIR/todo.txt`.
4. `default_file` from configuration.
5. A fallback `todo.txt` in the Git root, or the current directory outside Git.

CLI commands do not silently create a missing list; use `--create`.

Completed tasks stay in the todo file by default. Archiving moves them to
`done.txt` beside `todo.txt`, or to `<name>.done.txt` for a list named
`<name>.txt`. `DONE_FILE` names another done file, but only for a list found
through `TODO_FILE` or `TODO_DIR`.

### Filters

There is one filter language. `--filter`, the terms of `lsty ls`, saved
`[filters]` (listed in the TUI's Filters panel) and the TUI's `/` search all
use it. Terms are separated by spaces and all must match.

| Term                                  | Matches                                             |
| ------------------------------------- | --------------------------------------------------- |
| `milk`, `"two words"`                 | Text in the task; a capital makes it case-sensitive |
| `+project`, `@context`, `+`, `@`      | A project or context; `+` or `@` alone, any         |
| `+"a\|b"`, `@"say \"hi\""`            | A name that clashes with the filter language        |
| `key:value`, `key:`                   | A tag, or the tag with any value                    |
| `pri:A`, `pri:A-C`, `pri:<=B`, `pri:` | A priority, a range, a comparison, or any           |
| `due:<=+7d`, `t:today`                | A date compared with `<` `<=` `>` `>=` `=`          |
| `is:blocked`                          | A state                                             |
| `a\|b`                                | Either                                              |
| `-TERM`                               | Not that term                                       |

The date fields are `due`, `t` (threshold), `started`, `ended`, `created` and
`completed`; a date is `today`, a weekday such as `fri`, `+3d`, `-7d` or
`2026-10-01`. The states are `open`, `done`, `wontdo`, `doing`, `blocked`,
`later`, `overdue`, `archived`, `dangling` and `stale`. `lsty help` describes
the language.

The Filters panel lists the built-in filters Today, Overdue, Upcoming, Doing,
Waiting, No project and Won't do, then your custom ones.

In the TUI, `x` or a click on a project or context in its panel moves it through
or (`|`, with the one chosen before it), and (`&`), not (`-`) and off. The first
one chosen has nothing to join, so it shows `=` and goes on to `-` and off. The
title of the list shows the result in the filter language. Clicking a term with
the mouse (when enabled) removes that term.

`/` opens the filter text with a trailing space so the next word typed is a
term of its own. `Esc`, `Ctrl-l`, and `Ctrl-c` reverse the last change one
step at a time. `gc` clears it. `*` sets it to the projects and contexts of the
task under the cursor.

### Configuration

The default configuration file is `~/.config/lsty/config.toml`, including on
macOS. `XDG_CONFIG_HOME` changes the configuration root, and `LSTY_CONFIG`
selects an alternative configuration file.

A project can carry its own `.lsty/config.toml`, found by walking up from the
launch folder with the same stops as for `todo.txt`. It layers over the home
file, to keep a theme per project, and applies only when its folder holds the
todo file in use, so a `--file` list elsewhere never reads it. `LSTY_CONFIG`,
`-d` and `--no-config` skip it. `default_file`, `paste_command` and
`copy_command` are read from the home file only.

A minimal example:

```toml
theme = "catppuccin-frappe"
line_numbers = "hybrid"
auto_archive = false
```

**Files and writing.**

| Option              | Default | Accepts                               | Effect                                         |
| ------------------- | ------- | ------------------------------------- | ---------------------------------------------- |
| `default_file`      | unset   | a path; `~/` allowed                  | The todo file when none is found any other way |
| `auto_archive`      | `false` | `true`, `false`                       | Move completed tasks to the done file          |
| `include_creation`  | `true`  | `true`, `false`                       | Write a creation date on new tasks             |
| `keep_priority`     | `true`  | `true`, `false`                       | Keep a task's priority when it is completed    |
| `default_priority`  | unset   | one letter `A`-`Z`                    | The priority of new tasks                      |
| `priority_range`    | `"D"`   | one letter `A`-`Z`                    | Where raising starts and lowering stops        |
| `lock_timeout`      | `"2s"`  | a duration: `500ms`, `2s`, `4h`, `2d` | How long to wait for another writer's lock     |
| `claim_stale_after` | `"4h"`  | a duration                            | When an untouched claim counts as stale        |

**TUI.**

| Option              | Default                        | Accepts                                      | Effect                                                                  |
| ------------------- | ------------------------------ | -------------------------------------------- | ----------------------------------------------------------------------- |
| `theme`             | `"catppuccin-frappe"`          | a built-in or custom theme name              | The colour theme                                                        |
| `line_numbers`      | `"hybrid"`                     | `hybrid`, `absolute`, `relative`, `off`      | How rows are numbered                                                   |
| `leader`            | `"\\"`                         | one key in key notation                      | The leader key of `keys.toml` bindings                                  |
| `mouse`             | `true`                         | `true`, `false`                              | Act on clicks and the wheel                                             |
| `keep_adding`       | `false`                        | `true`, `false`                              | After a new task is written, start another below it                     |
| `inherit_project`   | `true`                         | `true`, `false`                              | A new task starts with the projects of the task beside it               |
| `inherit_context`   | `false`                        | `true`, `false`                              | A new task starts with the contexts of the task beside it               |
| `hidden_tasks`      | `["later", "archive", "done"]` | any of `later`, `blocked`, `done`, `archive` | What the list hides at launch (a task being done always shows)          |
| `sort`              | `"manual"`                     | a `--sort` field like `due` or `alpha`       | The order the list starts in (not used by the CLI)                      |
| `start_filter`      | unset                          | a filter name, built-in or from `[filters]`  | The filter active at launch                                             |
| `upcoming_days`     | `7`                            | 1 or more                                    | How far ahead `Upcoming` and due-date colours look                      |
| `show_sidebar`      | `true`                         | `true`, `false`                              | Show the projects, contexts and filters panel                           |
| `sidebar_min_width` | `80`                           | 0 or more                                    | The terminal width below which the sidebar is hidden                    |
| `show_detail`       | `true`                         | `true`, `false`                              | Show the detail panel                                                   |
| `detail_min_width`  | `120`                          | 0 or more                                    | The narrowest terminal that shows the detail panel beside the list      |
| `detail_position`   | `"right"`                      | `right`, `bottom`                            | Where `zi` starts: beside the list when wide enough, or below it        |
| `show_ids`          | `true`                         | `true`, `false`                              | Show the `id:` and `dep:` tags in a row's text                          |
| `list_lines`        | `3`                            | 1 or more                                    | The most rows a task takes in the list (`0` resets it)                  |
| `paste_command`     | unset                          | a command line                               | What reads the clipboard; unset tries `wl-paste`, `xclip` and `pbpaste` |
| `copy_command`      | unset                          | a command line                               | What writes the clipboard; unset tries `pbcopy`, `wl-copy` and `xclip`  |

In the TUI, `:set` changes most of the options for a session, for example
`:set sort=due`, `:set nomouse` or `:set list_lines?` to show one. `:set!`
also writes the change to the closest `config.toml`.

With `paste_command` or `copy_command` unset, the programs found are tried in
order until one succeeds.

```toml
# Saved filters, listed in the Filters panel after the built-in ones
[filters]
Urgent = "pri:A-B"
Errands = "@shop due:<=+7d"

# The actions shown in the hint row, per mode: normal, visual, insert,
# completion, command, panel, detail, help or picker.
[hints]
normal = ["toggle_complete", "insert_below", "undo", "help"]
```

Key bindings live in `keys.toml` and custom themes in `themes/` under the
configuration directory. `--no-config` ignores configuration, custom keys, and
custom themes.

## Scripts and agents

Use `--json` for structured CLI output.

### Concurrency

lsty coordinates same-machine reads and writes through advisory locks and
atomic writes. Other editors and tools might not honour these locks, so
simultaneous writes could conflict. Use lsty for mutations.

### Syncing

lsty is designed as a same-machine solution but it does detect the conflict
copies made by Syncthing, Dropbox and Nextcloud. The CLI prints a warning to
stderr, and the TUI to its status line. You will need to resolve conflicts
manually.

lsty cannot detect the conflict copies made by OneDrive, iCloud and Google
Drive, so be wary if considering concurrent writers. For a personal todo edited
in one place at a time, it is _probably_ fine.

If your sync tool can ignore files, have it ignore these:

```text
.*.txt.lock
.*.txt.lsty-*.tmp
```

### Compatibility and help

The CLI is inspired by todo.sh but may not always be a drop-in replacement. lsty
has been benchmarked against todo.sh for performance and compatibility, but lsty
intentionally diverges around todo.sh quirks.

```sh
lsty help                  # command overview, options, and environment variables
lsty help add              # help for one command
lsty help --agent          # coordination guidance for agents
lsty shorthelp             # the usage, as lsty -h
lsty command ls            # run a built-in, as todo.sh does to skip an add-on
lsty listaddons            # prints nothing: lsty has no add-ons
lsty report                # archive, then log the task counts to report.txt
lsty -pP ls                # todo.sh's short options go before the command
TODOTXT_VERBOSE=0 lsty ls  # no confirmations or footer
```

## Development

[just](https://just.systems) wraps cargo:

```sh
just tools   # once: the tools the other recipes use
just         # format, lint, test
just build   # release binary in target/release/lsty
just install # build and install lsty
just --list  # every recipe
```

## Usage tips

- Name projects after the current theme or batch of todos
- Align contexts with Conventional Commit names eg. `@fix` and `@feat`
- Assign a context for each type of user ie. `@human` and `@agent`
- `lsty next --start` works based on priority then `sort(manual)` order
- `AGENTS.md` can say to start todos by project, context or priority, one per
  agent
- Tell agents to include links to any related web pages or files; click to open
- Tell agents to post `@human` todos if making a forking decision
- Use the todo `id:` when typing to an LLM about a specific todo
- Tell agents to groom your written todos by `id:`
- Watch in the TUI for any stale tasks

## Background

I was struggling to keep up with agents reporting decisions and assumptions in
multiple scrolling terminals. I was aware of todo.txt and wondered what it
would be like if agents and I worked from the same list. No solution today
supports multiple local concurrent "users". The experiment was born.

lsty is primarily LLM generated. Not quite slop in that the architecture is
mine and I do review _some_ of the code, but my part is primarily _taste_,
priority, and trying different approaches to ensuring the quality of code
and product. Sadly it is going too well — you know what I mean.

lsty is now the centre of all of my agentic software development, and is
getting a little out of hand! Somewhere along the way a person called lsty a
"worse copy of tuxedo". It is not, and I now plan to continue demonstrating the
effectiveness of LLMs by donating all spare tokens to making lsty the most
featureful and considered terminal productivity application "in the world"!

I can dream 🤣

## Contributing

This is actively maintained. Bug reports, feature requests, and pull requests
are welcome. Please open an issue before any large change. See
[Contributing](https://github.com/skaragianis/lsty/blob/main/CONTRIBUTING.md).

## License

Licensed under the [Apache License, Version
2.0](https://github.com/skaragianis/lsty/blob/main/LICENSE).

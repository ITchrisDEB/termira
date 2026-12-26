# Plugins, scripts, vertical ruler and badges

## Plugins (`[[plugins]]`, action `plugins`, key `run:COMMAND`)

A plugin is a **command launched in the background, with no terminal**, with the context of the focused pane:

| Variable | Contents |
|---|---|
| `TERMIRA_PANE` | identifier of the focused pane |
| `TERMIRA_SOCKET` | control socket of this instance |
| `TERMIRA_CWD` | current directory of the pane (and working directory of the plugin) |

```toml
[[plugins]]
name = "hello"
description = "writes a line into the focused pane"
command = "termira --socket \"$TERMIRA_SOCKET\" msg send-text --pane \"$TERMIRA_PANE\" --enter 'echo hello'"

[keybindings]
"run:notify-send done" = ["ctrl+alt+n"]   # any command on a key
```

* The `plugins` action opens the plugin palette; the right-click menu has a **Plugins** submenu (shown when at least one
  plugin is configured, read each time the menu opens, so a plugin added to the file appears after the reload); the plugin
  gets the context of the pane that was right-clicked. `termira msg plugin NAME` launches one from a script.
* A plugin drives the application through `termira msg …`: the control API, with its guardrails, is what counts.
* The command comes from **your configuration**, never from a program's output; it goes through `sh -c`.
* No sandbox: a plugin has your user's rights. A plugin that keeps running is not waited on (no zombie).

### Tools in a pane (`terminal`)

By default a plugin has no terminal. `terminal` gives it one, like kitty's kittens or zellij's floating panes:

| `terminal` | The command runs in |
|---|---|
| `"none"` (default) | the background, with no terminal (above) |
| `"split"` | a new pane below the focused one |
| `"tab"` | a new tab |
| `"float"` | a **floating pane** centred over the tab (80 % × 70 %), drawn above the tiles with an accent frame |

```toml
[[plugins]]
name = "Processes"
command = "htop"
terminal = "float"
```

The pane gets the cwd and the profile of the focused pane and the same `TERMIRA_*` variables, and closes when the command
ends. A tab has one floating pane at most (asking for a second one focuses the first and says so); a split asked while
the floating pane has the focus splits the tile under it, and closing it gives the focus back to the tile it came from.
Floating panes are not saved in sessions.

## Script plugins: sandboxed Rhai in the process (`[scripting]`)

Besides external commands (above), termira runs **scripts inside its own process** with [Rhai](https://rhai.rs) (pure Rust, MIT OR Apache-2.0).
A plugin is a `.rhai` file in `~/.config/termira/plugins/` (`$XDG_CONFIG_HOME/termira/plugins/`, or `scripting.dir`).
The table is called `[scripting]` because `[[plugins]]` already names the external commands.

```toml
[scripting]
enabled = true          # default; with no plugin directory nothing runs
dir = ""                # empty = <config dir>/plugins
timeout_ms = 250        # wall-clock budget of one call (10 to 1000)
max_operations = 200000 # operations of one call
```

### Events (script functions, all optional)

| Function | Called when |
|---|---|
| `fn on_start()` | the plugin is loaded (window start-up, configuration reload, file change) |
| `fn on_command_end(command, ok, seconds)` | a shell command ends (OSC 133 `D`); `command` is its first line, `ok` a bool |
| `fn on_title(title)` | a program changes the pane title |
| `fn on_bell()` | a pane rings the bell |
| `fn on_output_line(line)` | a line of output is finished (not the alternate screen); cut at 4096 bytes, at most 200 lines a second per window (the next ones are skipped, never queued) |
| `fn on_pane_open(id)` | a pane is created (tab, split, layout, restored session) |
| `fn on_pane_close(id, exit_code)` | a pane is closed; `exit_code` is -1 when unknown |
| `fn on_focus(id)` | another pane gets the focus |
| `fn on_tab(index)` | another tab becomes active (1 = first) |
| `fn on_cwd(path)` | the directory of the pane changes (OSC 7); the first report of a pane is not an event |
| `fn on_ssh(user, host)` | the program in the foreground becomes `ssh` (`user` empty when the command line gives none) |
| `fn on_ssh_end()` | the foreground program is no longer `ssh` |

During a call, `pane_id()`, `cwd()`, `title()` and `profile()` describe the pane the event comes from (for `on_start`, the
focused pane). The complete reference, generated from the code, is [PLUGIN_API.md](PLUGIN_API.md) (`termira plugin api`).

A function with another number of parameters is not a handler. The top level of the file runs once at load, under the same limits.

### Host functions

| Call | Effect |
|---|---|
| `notify(msg)` | message in the window (toast; at most one toast every 3 s for all plugins) |
| `run_action(name)` | one of an **allow-list** of actions, checked in the runtime and again by the application: `new-tab`, `next-tab`, `prev-tab`, `last-tab`, `focus-next/prev/up/down/left/right`, `zoom-pane`, `equalize-panes`, `font-bigger/smaller/reset`, `scroll-page-up/down`, `scroll-line-up/down`, `scroll-top/bottom`, `prev-prompt`, `next-prompt`, `block-prev`, `block-next`, `search`, `command-palette`, `toggle-tab-bar`, `toggle-fullscreen`, `copy-last-output`, `toggle-status-bar`. Everything else (quit, close-*, paste*, reset-terminal, respawn-pane, reload/open-config, broadcast-*, read-only/passthrough, tmux-*, agent-*, send-*, export-*, and the `run:`/`spawn:`/`send:` forms) is refused |
| `set_badge(text)` | badge of the pane that raised the event (for `on_start`, which has no pane: the focused pane); `""` removes it |
| `set_title(text)` | title of that pane (like `msg set-title`); `""` gives back the automatic title |
| `set_tab_title(text)` | title of that pane's tab (like `msg set-tab-title`); `""` gives back the automatic title |
| `set_status(left, right)` | text of the status bar (`[window.status_bar]`, see [CONFIG.md](CONFIG.md)); `""` gives that side back its template |
| `send_text(text)` | types printable text into that pane. **Control characters and invisible or direction-changing ones are refused** (no Enter, Escape or Ctrl codes; no U+2028/2029, bidi marks and overrides, zero-width characters, BOM), 4096 bytes at most: a plugin can fill a command line, never run it. `msg send-text` writes as-is (control API protected by the 0600 socket); a script gets the stricter rule |
| `split(direction)` | splits that pane, `"right"` or `"down"`, with the profile's shell (never a command) |
| `new_tab()` | opens a tab with the profile's shell |
| `set_profile(name)` | gives that pane another profile of the configuration (theme, font, badge); the `[[auto_profile]]` rules apply on top again |
| `open_layout(name)` | opens a layout of the configuration (`[layouts.NAME]`) in a new tab |
| `log(msg)`, `print(x)`, `debug(x)` | diagnostic log (`termira --debug`); nothing is written to the terminal |

`notify`, `set_badge`, `set_title`, `set_tab_title`, `set_status` and `log` silently strip the same characters and keep 512 at most. A handler may make 32 host calls at most, and 4 of them that create panes (`split`, `new_tab`, `open_layout`); a plugin creates 20 panes a minute at most. An unknown profile or layout is refused and reported. Calls only *record* a request: the application validates and applies it afterwards.

### Plugins attached to panes

Like kitty's watchers, a plugin can follow only some panes:

```toml
[profiles.prod]
scripts = ["prod-guard"]          # also in an [auto_profile.override]
```

`termira msg script-attach NAME [--pane ID]` attaches it to one more pane, `--detach` removes it. A plugin attached to at
least one profile or pane gets only the events of its panes; a plugin attached nowhere gets the events of every pane, as
before. The names are those of the `.rhai` files without the extension.

### Example plugins

```rhai
// failed.rhai: shout when a long command fails
fn on_command_end(cmd, ok, seconds) {
    if !ok && seconds >= 10 {
        notify(`${cmd} failed after ${seconds} s`);
        set_badge("FAILED");
    }
}
```

```rhai
// ssh-badge.rhai: show the remote host in the badge
fn on_title(title) {
    if title.starts_with("ssh ") { set_badge(title.sub_string(4)); } else { set_badge(""); }
}
```

```rhai
// quiet-bell.rhai: turn the bell into an action
fn on_bell() { run_action("next-tab"); }
```

```rhai
// prod-guard.rhai: red theme on ssh to production, back on exit
fn on_ssh(user, host) { if host.ends_with(".prod.example") { set_profile("prod"); notify(`${user}@${host}`); } }
fn on_ssh_end() { set_profile("default"); }
```

```rhai
// project.rhai: open the project layout when entering it
fn on_cwd(path) { if path.ends_with("/projects/web") { open_layout("web"); } }
```

### Security model and limits

* **No access to the system**: no file, network, process, environment, module (`import`) or `eval`; the engine only has Rhai's pure standard library and the host functions above.
* **Per call**: 200,000 operations, 250 ms wall clock (checked every 256 operations), call depth 32, expression depth 64, strings of 64 KiB, arrays and maps of 4096 entries, 256 variables, 128 functions, plugin files of 256 KiB. Past a limit the call is aborted.
* **Native calls overshoot**: the limits are checked between operations. A single native call (a big `sort`, a string function on a 64 KiB string, a regex-like search) runs to its end even if the budget is gone; the size limits bound how long that can be, but the 250 ms is a budget, not a hard real-time guarantee. A call that takes too long is reported and counts as a failure.
* **Circuit breaker**: after 3 consecutive failures (error, timeout, panic) a plugin is disabled, reported once, until its file changes. A success resets the count. A panic inside the script engine is caught and treated as a failure.
* **Reports are limited**: the same message of the same plugin is shown once per 30 s, and toasts are rate-limited.
* **Errors are reported, never fatal**: a syntax error, a `throw`, a timeout or an oversize string shows a message (and a line on stderr) and the other plugins and the terminal go on. A file that failed is retried only when it changes.
* **Hot reload**: the directory is rescanned (at most every 2 s, when an event arrives); a new or changed file is reloaded and gets `on_start`, a removed one is forgotten. Configuration reload recreates the runtime.
* Event data (a command line, a title) comes from programs: it reaches the script as an inert string, and a script that returns it to `send_text` still cannot send control characters.
* **Plugins are trusted code of the user.** The sandbox limits what a plugin can *do*, not who may install one: anyone who can write into the plugin directory can make your terminal type, notify and run the allowed actions. Hence: symbolic links are never followed (a `.rhai` link is ignored), files are read through a 256 KiB cap, and a warning is given when the directory is writable by group or others (`chmod go-w`). Only install plugins you have read.
* One runtime per window. Loading is limited to files of the plugin directory: no `include` between plugins.

### Command line

* `termira plugin list`: plugins found, with their handlers; load errors on stderr (exit status 1).
* `termira plugin check FILE`: compile and run the top level under the limits (exit status 2 on error).
* `termira plugin run FILE EVENT [ARG]... [--cwd DIR] [--title T] [--profile P]`: runs one handler outside the window and
  prints the effects it asks for, one per line (nothing is applied). Example: `termira plugin run prod-guard.rhai on_ssh root db.prod.example`.
* `termira plugin api`: the events and host functions ([PLUGIN_API.md](PLUGIN_API.md)).

Code: `crates/termira-plugin` (runtime, tests of every limit) and `crates/termira/src/app/scripting.rs` (events and effects).

## Scripts: `termira msg script FILE`

One `msg` command per line; `#` comment; `sleep SECONDS` (0 to 3600); single or double quotes; stop at the first
error; no script inside a script; file of 1 MiB at most. Scripting stays optional: everything can also be done by hand.

```
# open two panes and run htop in the second
split vertical
sleep 0.3
send-text --enter 'htop'
```

## Vertical ruler: `ruler_column` (profile)

A thin line at the chosen column (0 = none), to mark the 80 or 100 columns (idea of Contour's line markers).

## Badges: `profiles.*.badge`

A discreet tag in the top-right corner of the profile's panes: a template with the variables of titles (`{title}`, `{cwd}` as a full path, `{profile}`, `{git_branch}`, `{exit}`… see [CONFIG.md](CONFIG.md)).
Difference from iTerm2: it is a badge the size of the interface, not a watermark in large letters.

## Instant Replay (`instant-replay`, `ctrl+alt+r`)

While output is arriving, the visible screen of each pane is kept as text (at most one snapshot per second, no duplicate),
up to `[general] replay_snapshots` per pane (120 by default, 0 = nothing is kept; in memory only, never on disk). The action opens an
overlay: Left/Up and Right/Down walk through time, Home/End go to the ends, Enter copies the snapshot, Escape closes. Text
only: colors are not kept.

## Smooth scrolling (`smooth_scroll`, profile)

The wheel no longer jumps; it scrolls by shrinking steps (one third of the remainder every 16 ms). Disabled by default (some
like it, others do not). It follows lines, not pixels.

# Configuration files

A main file and "drop-in" files (increasing priority: drop-in < `include` < main file; tables
are merged key by key, lists and values are replaced).

    ~/.config/termira/
      config.toml          main file; `include = ["other.toml"]`
      keybindings.toml     merged into [keybindings]
      profiles/NAME.toml   the keys of [profiles.NAME]
      themes/NAME.toml     the keys of [themes.NAME]
      layouts/NAME.toml    the keys of [layouts.NAME]

Example of a profile per file, with inheritance (`profiles/prod.toml`):

    extends = "default"        # inherits from another profile
    theme = "high-contrast"
    shell = "/usr/bin/ssh"
    shell_args = ["prod.example.com"]
    persistent = true          # the shell survives the window closing
    minimum_contrast = 4.5

Profiles are also accepted inline (`[profiles.prod]` in `config.toml`); the two merge. Unknown keys
are errors, and so are `extends` and `include` cycles. Every modified file is hot-reloaded.
See `man termira.toml` for every key and `termira config validate` to validate.

# GPU rendering

    cargo build --release -p termira --features gpu

`[appearance] renderer = "auto" | "gpu" | "software"` (`--software-rendering` forces software). The GPU engine (wgpu, Vulkan/GL)
replays the draw commands of the software engine: one textured quad per rectangle or glyph, R8 glyph atlas, premultiplied
alpha blend. It is disabled by default to keep the dependency tree short (wgpu adds about a hundred crates).

## `termira config` subcommands

A single way to do each thing: the old global options (`--check-config`, `--dump-config`, `--list-themes`…) have
been removed in favor of these subcommands. `--config FILE` (or `-g`, or `$TERMIRA_CONFIG`) chooses another file.

| Command | Role |
|---|---|
| `config validate` | Unknown keys (with a suggestion), values out of range, structure errors; code 2 if invalid |
| `config show [--effective]` | The file as written, or the effective configuration (defaults + file) |
| `config diff` | What differs from the defaults (`~` modified, `+` added, `-` removed) |
| `config get KEY` | Effective value of a key, for example `appearance.padding` |
| `config set KEY VALUE` | Writes a key **keeping comments and formatting**; refuses (file unchanged) an unknown key or an invalid value |
| `config path` / `config init` | Path of the file; commented starter file (never overwrites) |
| `config import FORMAT [FILE]` | Converts Alacritty, Ghostty, kitty, iTerm2 or Terminator to TOML on standard output; notes about what has no equivalent go to standard error |
| `config list-profiles`, `list-layouts`, `list-themes`, `list-keys`, `list-actions`, `list-fonts` | Lists |

Not done: import of themes alone (the functions exist in `termira-config`, the command does not), the value of a key of an
array of tables (`config set` writes simple values).

## Automatic profile change (`[[auto_profile]]`)

Each pane changes profile, theme included, according to the SSH host, the user, the directory or the foreground command.
The context is reread when the directory (OSC 7) or the command changes; the rule with the highest `priority` wins (on a tie, the first in the
file). `override` applies profile fields on top of the chosen profile.

```toml
[[auto_profile]]
name    = "production"
host    = ["prod-*", "*.example.com"]   # read from the foreground `ssh [user@]host` line
profile = "red"
priority = 10

[[auto_profile]]
cwd = "~/work/*"
[auto_profile.override]
theme = "default-light"
```

`termira msg list` shows each pane's profile and the rules that apply to it. Limits: the host and the user are
known only for a local terminal that launches `ssh` (not for a persistent `keeper` terminal, which does not pass the command line);
a font override applies only to the focused pane.

## Preferences in the application (`ctrl+comma`, action `preferences`)

Every simple setting of the schema, by section, searchable as you type. For each: the current value, the default value and
the help; `●` marks those that are written in the file. Enter opens the input (TOML: `4.0`, `true`, `"text"`; a bare word is a
string), Enter writes into the file **keeping the comments** and reloads: theme, font or cursor change at once. An empty
input resets the default (the key leaves the file). An invalid value (out of range, bad value of a closed list) is
refused with the message, the file stays intact. Writes are atomic (neighboring file then rename).

**Live preview**: while typing a setting, the value is applied to the in-memory configuration (theme, font, cursor… change
before your eyes) with nothing written; an invalid value leaves the last valid preview, Escape restores the configuration from before.

**Shortcut editor** (action `keys-editor`): every action with its keys, search as you type; the input takes keys
separated by commas, `-` disables the action, an empty input restores the default keys. A key already taken by another action is
**refused by naming it** (conflict detection). Written into `[keybindings]` keeping the comments.

**Profiles and themes in the preferences**: under the simple settings, a "Profiles" section (each profile with all its settings;
`+ New profile…` creates `[profiles.NAME]` with `extends = "default"`; `− Delete profile NAME` after confirmation) and a "Custom
themes" section (each custom theme: colors and palette). Everything goes through the same writing that keeps the comments; the result is
validated by the real load (includes, `extends`, files dropped alongside) before it is written. A profile defined in a file under
`profiles/` is not deleted from here (explicit message).

Not done: creating a theme, editing layouts and key tables in the interface (to be done in the file). The interface is
drawn by the application (no external toolkit).

## First-launch wizard

If no configuration file exists (and without `--config`), three questions open on the first start: **theme**, **font**
(ligature fonts and Nerd Fonts are flagged and listed first) and **shortcut style** (Terminator by default, or
tmux: *leader* key `ctrl+b` then `c`, `n`, `p`, `x`, `-`, `\`). Each answer is written at once into the file, whose
commented template is kept, and reloaded: the theme changes before your eyes. Escape quits at any time; the file then exists and
the wizard does not come back. The `setup-wizard` action reopens it. Seen on screen (first question); the answers are tested in
`termira-config` (the resulting file is valid, comments included), not simulated on the keyboard.

## Chained shortcuts

A shortcut can be a sequence of keys separated by `>` (like Ghostty):

```toml
[keybindings]
new-tab = ["ctrl+a>c"]          # ctrl+a, then c
close-tab = ["ctrl+a>w>x"]      # ctrl+a, then w, then x
```

Each prefix becomes an implicit one-shot key table: the next key runs the action or continues the chain, any other
key (Escape included) abandons the chain with nothing sent to the terminal. The prefix is shown at the bottom left while waiting (`ctrl+a>`).
A `>` preceded by `+` is the key itself (`ctrl+>`). Conflicts are configuration errors: first key already bound to another
shortcut, two actions for the same chain, a chain that extends another. Limits: only in `[keybindings]` (not in the
`[key_tables.*]` tables), the chain is **abandoned after 2 seconds** with no next key (fixed delay, not configurable), and the interactive part (pressing the keys) could not be tried for real
(no keyboard input in a virtual session): table construction is tested, not the keyboard event loop.

## Create a theme and save a layout from the application

* **Preferences** (`ctrl+comma`) → "+ New theme…": creates `[themes.NAME]` in the configuration file as a **copy of the active theme** (every
  required key written at once, file comments kept), then its colors are edited one by one in the same list; activate it with
  `appearance.dark_theme` or `appearance.light_theme`. Names of built-in themes are refused.
* **Action `layout-save`**: saves the window's tabs and splits into `layouts/NAME.toml` (configuration directory), with each
  pane's directory, its title, its group and its profile (if it is not the default profile); the layout is reloaded at once and is launched
  from the layout launcher. An existing file is never overwritten. Commands running in the panes are not saved.
* Not done: editing an existing layout or key table in the interface (done in the file); typing the name in the overlay
  could not be tried for real (no simulated keyboard), the files produced are tested on reread.

## Horizontal scrolling and line times

* **No-wrap view** (action `toggle-horizontal-scroll`, `ctrl+alt+h`): the pane gets a grid `appearance.horizontal_scroll_columns` wide (default 240, 20 to 2000) and the window shows a part of it, so long lines are not wrapped. Scroll sideways with `shift`+wheel (or a horizontal wheel), the actions `scroll-left` / `scroll-right` (`shift+alt+left` / `shift+alt+right`, a third of the width per step); a thin bar at the bottom edge shows where the window is. The view follows the cursor when it leaves the window. The mouse (selection, reporting) counts from the first visible column. The shell is told the wide size, so it wraps at that width; switching the mode off goes back to the window width (the text reflows). Limit: enlarged text (OSC 66) is not shifted.
* **Line times** (`appearance.line_timestamps`, action `toggle-line-times`, `ctrl+shift+alt+l`): the time each line was first written, right-aligned in the margin of the line (`HH:MM:SS`, local time). The alternate screen is not stamped; a line rewritten later keeps its first time; after a resize with reflow the times can shift by a few lines. The times per command block stay under `appearance.block_timestamps`.
* **VT320 status line**: a program can write a line under the screen with DECSSDT 2 (`CSI 2 $ ~`), DECSASD 1 (`CSI 1 $ }`), the text, then DECSASD 0 (`CSI 0 $ }`); the pane loses one row while the line exists. See `docs/CONFORMANCE.md` (D18).

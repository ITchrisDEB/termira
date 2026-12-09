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
    dark_theme = "high-contrast"
    light_theme = "high-contrast"
    padding = 6.0
    shell = "/usr/bin/ssh"
    shell_args = ["prod.example.com"]
    persistent = true          # the shell survives the window closing
    minimum_contrast = 4.5

Profiles are also accepted inline (`[profiles.prod]` in `config.toml`); the two merge. Unknown keys
are errors, and so are `extends` and `include` cycles. Every modified file is hot-reloaded.
See `man termira.toml` for every key and `termira config validate` to validate.

## Where a setting lives (format version 2)

Everything seen **inside a pane** belongs to its profile: light/dark mode and themes (`color_mode`, `dark_theme`,
`light_theme`), font, cursor, opacity, `padding`, `scrollbar`, `block_gutter`, `block_timestamps`, `line_timestamps`,
`ruler_column`, `smooth_scroll`, `horizontal_scroll_columns`, background image, shell, selection, scrolling. Two panes with
different profiles show different values side by side. **`[window]`** holds what belongs to the window itself: `renderer`,
`gpu`, `text_engine`, `tab_bar`, `pane_titlebars`, `separator_width`, `separator_color`, `blur`, `borderless`, `shader`,
`ui_font_size`, `width`, `height`. Each setting exists in one place only.

The settings window (`ctrl+comma`) follows the same order: one page per profile (colours, text and cursor, inside the pane,
background image, shell, scrolling, selection and clipboard, bell), then Window, General, Shortcuts (with the leader key),
Agents, Sessions, Broadcast, Links and hints, Drop-down window, Launcher and plugins, custom themes, and "Create and import"
(new profile, new theme, open the file, import another terminal). A change applies at once; the few settings read only when something starts say so in their help (renderer and GPU:
new windows; text engine: restart; shell, directory, scrollback: new panes). The `block-toggle-gutter`, `block-toggle-times`,
`toggle-line-times` and `toggle-scrollbar` actions change what the window shows until a reload changes the same setting.

A profile key is written where the profile is defined: in `profiles/NAME.toml` when that file exists (and the main file does
not set the key, since the main file wins), otherwise in `config.toml`. `termira config set` does the same.

**Files written before version 2** (`[appearance]`, and a profile's single `theme`) still load. When a window opens, termira rewrites
them once: `version = 2` is stamped, the window keys move to `[window]` (`window_width`/`window_height` become
`width`/`height`), the other `[appearance]` keys are copied into every profile that has no `extends` (and does not already set
them), and `theme = X` becomes `dark_theme = X` plus `light_theme = X`. Comments are kept, `profiles/*.toml` files are
migrated too, and each rewritten file is first copied to `NAME.bak-vN`. `termira config get appearance.padding` and
`config set` on an old key say where it went.

# GPU rendering

`[window] renderer = "auto" | "gpu" | "software"` (`--software-rendering` forces software). The GPU engine (wgpu: Vulkan,
then OpenGL ES; Metal on macOS) replays the draw commands of the software engine: one textured quad per rectangle or glyph, R8
glyph atlas, premultiplied alpha blend. It is built by default; `--no-default-features` builds the CPU renderer only.

`window.gpu = "auto"` draws on the GPU that drives the screen (on a laptop or a desktop with an integrated and a discrete
GPU, the other one would cost a copy between them); `integrated`, `discrete` or part of an adapter name choose another.
`termira gpu` lists the adapters, their API, the window composition modes they offer and whether the window can be translucent.

## Window transparency

`profiles.NAME.opacity` (Settings › profile › *Window opacity*, a slider; actions `increase-opacity`, `decrease-opacity`,
`reset-opacity`): 1 = opaque. Text stays opaque, and so do cells with their own background colour unless
`opacity_cells = true`. Below 0.85 the contrast between text and background is raised to at least 4.5:1, below 0.6 without blur
to 7:1 (`minimum_contrast` wins when higher). `window.blur` asks the compositor to blur what is behind the window:
`ext-background-effect-v1` (KDE Plasma 6.7+, GNOME 51+, niri), else KDE's own protocol, macOS, nothing elsewhere.
`profiles.NAME.background_opacity` is something else: the weight of the background image.

| System | Translucent window |
|---|---|
| Wayland, Vulkan (AMD, Intel, NVIDIA) | yes |
| X11, Vulkan on Mesa (AMD, Intel) | yes |
| X11, NVIDIA driver | no: its Vulkan offers only opaque windows on X11 (the slider says so) |
| macOS, Metal | yes |
| OpenGL ES fallback (old GPUs) | no (wgpu's GL backend is opaque) |
| CPU renderer | X11 (32-bit visual) and Wayland (`ARGB8888` shared memory, `shm.rs`); not macOS |

## `termira config` subcommands

A single way to do each thing: the old global options (`--check-config`, `--dump-config`, `--list-themes`…) have
been removed in favor of these subcommands. `--config FILE` (or `-g`, or `$TERMIRA_CONFIG`) chooses another file.

| Command | Role |
|---|---|
| `config validate` | Unknown keys (with a suggestion), values out of range, structure errors; code 2 if invalid |
| `config show [--effective]` | The file as written, or the effective configuration (defaults + file) |
| `config diff` | What differs from the defaults (`~` modified, `+` added, `-` removed) |
| `config get KEY` | Effective value of a key, for example `profiles.default.padding` |
| `config set KEY VALUE` | Writes a key **keeping comments and formatting** (a profile key goes to `profiles/NAME.toml` when it exists); refuses (file unchanged) an unknown key or an invalid value |
| `config path` / `config init` | Path of the file; commented starter file (never overwrites) |
| `config import FORMAT [FILE]` | Converts Alacritty, Ghostty, kitty, iTerm2, Terminator or WezTerm to TOML on standard output; notes about what has no equivalent go to standard error |
| `config list-profiles`, `list-layouts`, `list-themes`, `list-keys`, `list-actions`, `list-fonts` | Lists |

From the settings window (page "Create and import", "Import from …", one entry per configuration found where that
terminal keeps it), the import is applied: every converted value that differs from the defaults is written into
`config.toml`, comments kept, after a copy of the previous file to `config.toml.bak-import-FORMAT`; the report goes to
`imported-FORMAT.toml`. All or nothing: if the result would be invalid, `config.toml` is left unchanged.

WezTerm: `wezterm.lua` is a Lua program and termira runs no Lua. The importer reads the literal assignments
(`config.font_size = 12`, `config.keys = { ... }`, `table.insert(config.keys, ...)`, `return { ... }`) and the calls
`wezterm.font`, `wezterm.font_with_fallback` and `wezterm.action.*`; a value computed at run time (function, condition,
concatenation, `wezterm.on` handler, `require`d module) is reported as not translated. `color_scheme` maps to a built-in
theme of the same name only (Tokyo Night, Catppuccin, Dracula, Gruvbox, Nord, One Dark, Solarized, Tango); for another
scheme, import its file with `termira theme import`. WezTerm's `SplitHorizontal` (new pane on the right) is termira's
`split-vertical`, and `SplitVertical` is `split-horizontal`.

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

## Settings window (`ctrl+comma`, action `preferences`, or right click → Settings…)

A window drawn by termira itself (no external toolkit), used with the mouse or the keyboard:

* **Pages** on the left: one page per profile first (`Profile: NAME`, the default one on top, in sections: colours, text and
  cursor, inside the pane, background image, shell, scrolling, selection and clipboard, bell), then **Window**, General,
  **Shortcuts** (leader key, then every action with its keys), Agents, Sessions, Broadcast, Links and hints, Drop-down window,
  Launcher and plugins, one page per custom theme (`Theme: NAME`) and **Create and import** (new profile, new theme, open
  `config.toml`, import from another terminal). See "Where a setting lives" above.
* **A control per kind of setting**: check box (click or Enter toggles), list of values (`‹ ›` or ← → step through it, a click
  on the value opens the list: themes, installed monospace fonts, profiles, closed lists), number (`‹ ›` or ← → add or remove a
  step chosen from its range, Enter types an exact value), text (click or Enter opens the input). Dark and light theme lists
  only offer themes of that brightness (the current value stays listed).
* **Text fields** (setting values, shortcuts, names): a text setting shows its bare text (`alt`, `#282a36`, a path), the TOML
  quotes are added when written; numbers and lists are typed as TOML (`12`, `["a", "b"]`). ← → Home End move the cursor
  (also Ctrl+A / Ctrl+E), Backspace and Delete erase, Ctrl+U erases before the cursor, Ctrl+K after it, Ctrl+W (or
  Ctrl+Backspace) the word before it; Ctrl+V, Ctrl+Shift+V or Shift+Insert (Cmd+V on macOS) paste on one line. A refusal
  (invalid value, key already taken) is shown in full above the field.
* **Search**: typing searches every page at once (name, key, help); pasting works there too, Ctrl+U or Escape clears the
  search, a second Escape closes.
* `●` marks a setting written in the file; `↺` (or Delete) gives it back its default value (the key leaves the file). Setting a
  value back to its default (a check box unticked, for example) also removes the key, except in a profile that inherits
  another one, where a missing key would mean "inherit".
* The footer shows the key, its help, its default value, its range and the result of the last change (on two lines when long).
* The window always shows the values in force: after a change made elsewhere (the file edited, another window) it is rebuilt,
  so ← → start from the real value. The selected row stays on screen and on its page when pages are added (new profile or
  theme: the window opens its page).
* The leader key's delay needs the leader key itself: set **Key** first (e.g. `ctrl+a`), then **Timeout ms** (1000 by default).

Every change is written into the file **keeping the comments**, validated by the real load (includes, `extends`, files dropped
alongside; an invalid value is refused with its message and the file stays intact, writes are atomic), then the configuration is
reloaded: theme, fonts or cursor change at once. While typing a value, the **live preview** applies it in memory without writing;
Escape restores the configuration from before and comes back to the window.

**Shortcuts**: the page lists every action with its keys; Enter or a click opens the input (keys separated by commas, `-`
disables the action, empty restores the default). A key already taken by another action is **refused by naming it**. Also
reachable on its own with the action `keys-editor`.

**Profiles and themes**: "New profile…" creates `[profiles.NAME]` with `extends = "default"`, "New theme…" copies the active
theme; each gets a page of its own. A profile other than the default one has "Delete profile NAME" (after confirmation). A profile
defined in a file under `profiles/` is not deleted from here (explicit message).

Not done in the window: layouts, key tables, trigger and launcher lists (edit them in the file, "Open the configuration file").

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
  a profile's `dark_theme` or `light_theme`. Names of built-in themes are refused.
* **Action `layout-save`**: saves the window's tabs and splits into `layouts/NAME.toml` (configuration directory), with each
  pane's directory, its title, its group and its profile (if it is not the default profile); the layout is reloaded at once and is launched
  from the layout launcher. An existing file is never overwritten. Commands running in the panes are not saved.
* Not done: editing an existing layout or key table in the interface (done in the file); typing the name in the overlay
  could not be tried for real (no simulated keyboard), the files produced are tested on reread.

## Horizontal scrolling and line times

* **No-wrap view** (action `toggle-horizontal-scroll`, `ctrl+alt+h`): the pane gets a grid `horizontal_scroll_columns` (profile) wide (default 240, 20 to 2000) and the window shows a part of it, so long lines are not wrapped. Scroll sideways with `shift`+wheel (or a horizontal wheel), the actions `scroll-left` / `scroll-right` (`shift+alt+left` / `shift+alt+right`, a third of the width per step); a thin bar at the bottom edge shows where the window is. The view follows the cursor when it leaves the window. The mouse (selection, reporting) counts from the first visible column. The shell is told the wide size, so it wraps at that width; switching the mode off goes back to the window width (the text reflows). Limit: enlarged text (OSC 66) is not shifted.
* **Line times** (`line_timestamps` of the profile, action `toggle-line-times`, `ctrl+shift+alt+l`): the time each line was first written, right-aligned in the margin of the line (`HH:MM:SS`, local time), never over the text: a line that reaches the margin (a
prompt with its own right-aligned clock, a long line) shows no time. The alternate screen is not stamped; a line rewritten later keeps its first time; after a resize with reflow the times can shift by a few lines. The times per command block stay under the profile's `block_timestamps`.
* **VT320 status line**: a program can write a line under the screen with DECSSDT 2 (`CSI 2 $ ~`), DECSASD 1 (`CSI 1 $ }`), the text, then DECSASD 0 (`CSI 0 $ }`); the pane loses one row while the line exists. See `docs/CONFORMANCE.md` (D18).

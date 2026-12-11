# Release notes and default-value policy

**Default values are stable**: they are frozen by a test (`crates/termira-config/tests/fixtures/defaults_v2.toml`, compared with
`termira config show --effective` of an empty file). A change of default is therefore always deliberate: it fails this
test, and must come with a versioned migration (`version = N` in the file, backup `NAME.bak-vN` before rewriting) and a line
in the "Default value changes" section below. Added settings keep the previous behavior by default.

## 1.6.3 (2026-12-10)

Fixed:
- **No frozen copy of a running program after a session restore.** When termira was closed while a program ran in a pane
  (claude, vim, htop, a music player…), the saved text of that pane was its screen: restoring showed that screen, frozen and
  without colors, above the new shell's prompt. The text is now saved up to the prompt of the running command (shell
  integration marks, OSC 133): only the history of finished commands comes back, and a pane where the program was the first
  command reopens empty. A program that draws over the screen in place (top, watch) overwrites the history shown above its
  prompt: the text is cut where it started drawing, so only the history scrolled out of the screen is kept. A full-screen
  program's alternate screen is never saved: the shell's own screen is read instead, also without shell integration.

## 1.6.2 (2026-12-10)

Added:
- **Plugins in the right-click menu.** A "Plugins" submenu lists every `[[plugins]]` of the configuration (name and
  description, in the file's order), followed by "Plugin palette…". It is built each time the menu opens: a plugin added to
  the file appears as soon as the configuration is reloaded, without restarting. The right click focuses the pane under the
  pointer first, so the plugin runs with that pane's context (`TERMIRA_PANE`, `TERMIRA_CWD`). Without any plugin the submenu is
  not shown. Scripts (`.rhai`) react to events and have no menu entry.
- **`session.restore_cwd`** (default `false`): with `session.restore = true`, termira reopens the same tabs and splits, and
  each pane now starts like a new one, in its **profile's directory** (the home directory for `cwd = "inherit"`, or the
  `--working-directory` given on the command line), not in the last directory visited with `cd`. `restore_cwd = true` brings
  back the previous behavior: every pane reopens where it was. A persistent pane that is reattached keeps its running shell,
  and so its directory, either way.

Fixed:
- **One prompt after a session restore.** The saved text of a pane ended with the prompt the shell was waiting at; restoring
  showed it above the new shell's prompt, so every reopening added one more identical prompt line. The text is now saved up to
  that prompt (found through the shell integration marks, OSC 133): a pane reopens with its history and a single prompt, and an
  empty pane with the prompt alone. While a command runs, or without shell integration, the whole text is kept as before.
- **No more stray characters typed at the prompt when termira is reopened** (persistent panes). Reattaching to a pane replays
  its history, and that history contains the questions programs asked the terminal (version, size in pixels, synchronized
  output, keyboard protocol, colors). termira answered them again, and the shell received the answers as if they had been
  typed: `>|termira(1.6.2)…62;4;22c…19;8t…2026;2$y` at the prompt, one more series at every reopening. The replayed history is
  now shown without acting: no answer, no clipboard write, notification or bell. The keeper marks the end of what was already
  seen live (output written while no window was attached is still answered normally, once); with a keeper started by an older
  version, the replay ends after a short silence. `termira keeper attach` drops the outer terminal's answers to the replay, and
  a mux pane restarted with its old history no longer answers it into the new shell. New panes, tabs and windows were not
  affected. Characters already typed by the old version stay in the history of existing panes (shown once, never answered):
  `clear` or a new pane starts clean.

## 1.6.1 (2026-12-10)

Fixed:
- **Dropping files on the window under Wayland.** A file dragged from Dolphin, Nautilus or a browser could not be dropped on
  termira: the pointer showed "forbidden" over the window. The window library used by termira (winit) only reports drops on
  X11, Windows and macOS; under Wayland it never registers the window as a drop target. termira now does it itself
  (`wl_data_device`, on the Wayland connection it already has, no new dependency): the dropped files are written as their
  paths, decoded from `file://` (spaces, accents) and quoted for the shell, separated by spaces, into the **pane under the
  pointer**, which takes the focus. Dropped text is pasted as it is. Only "copy" is offered to the source, so a file manager
  never moves or deletes the file.
- **A dropped file is pasted, not typed**, on every platform: programs that use bracketed paste (Claude Code and other agents,
  editors, shells) receive the path and name of the file as one paste, as with Ctrl+Shift+V.

Security:
- `p521` 0.14.1 and `ecdsa` 0.17.1 (RUSTSEC-2026-0662). termira only *verifies* P-521 signatures (TLS certificates of the
  optional assistant) and never signs, so it was not exposed; the update clears the advisory.

## 1.6.0 (2026-12-09)

Fixed (found by trying every option of the settings window, one by one):
- **The settings window follows a reload.** After a change made elsewhere (the file edited, another window), it kept the old
  values and ← → started from them (a font size shown as 12 while the file said 10 became 13). It is now rebuilt on every
  reload, on the same page and the same setting.
- **Real text fields** in the settings and every prompt: a text setting shows its bare text (`alt`, not `"alt"`; an empty one no
  longer starts with `""`), the quotes are added when written; ← → Home End move the cursor, Delete, Ctrl+U / Ctrl+K /
  Ctrl+W erase, and pasting works (Ctrl+V, Ctrl+Shift+V, Shift+Insert, Cmd+V on macOS), in the fields and in the settings
  search. A refusal (invalid value, shortcut already taken) is shown in full, wrapped, instead of being cut off.
- **Background image with the GPU renderer**: it was never drawn (only the software renderer had it). Panes using different
  images each get theirs.
- **Leader key delay**: "Timeout ms" showed an empty value and → failed with "leader.key: missing required key". It shows its
  default (1000) and says to set the leader key first.
- The selected row no longer disappears below the list (entering a section, End, a new theme page): section headings are
  counted. After "New profile…" / "New theme…" the window opens the new page; after an import it stays where it was.
- An error no longer repeats the key (`themes.x.background: themes.x.background: …`); a long result takes two lines of the
  footer, and it is cleared when another page is opened (it no longer reads as if it were about that page's settings).
- Line times (`line_timestamps`) are no longer drawn over the text: a line that reaches the margin (a prompt with its own
  right-aligned clock) shows no time.
- The macOS `.dmg` has its laid-out window again (background, app next to the `Applications` link), without recording the build
  machine's user name: the build refuses an image whose layout names a home folder.
- The dark theme list offers dark themes and the light theme list light ones.
- A setting set back to its default (a check box unticked…) leaves the file instead of being written as `= false` (not in a
  profile that inherits another one, where a missing key means "inherit").
- Writing a value keeps the column of an aligned end-of-line comment (a comment written right after the value stays there).

## 1.5.0 (2026-12-08)

Changed:
- **One place per setting.** Everything drawn inside a pane is now set per profile: `color_mode`, `dark_theme`, `light_theme`
  (they replace the profile's single `theme`, which overrode the light/dark choice and made the Appearance page look broken),
  `padding`, `scrollbar`, `block_gutter`, `block_timestamps`, `line_timestamps`, `horizontal_scroll_columns`, `ruler_column`,
  `smooth_scroll` and the background image keys. Two panes with different profiles show their own values side by side.
  `[appearance]` becomes `[window]` for what belongs to the window (`renderer`, `gpu`, `text_engine`, `tab_bar`,
  `pane_titlebars`, `separator_width`, `separator_color`, `blur`, `borderless`, `shader`, `ui_font_size`, `width`, `height`).
- **Configuration format version 2.** A file written before is rewritten once at start-up, comments kept, after a copy to
  `config.toml.bak-vN`: window keys move to `[window]`, the other `[appearance]` keys go into every profile without
  `extends`, `theme = X` becomes both themes; `profiles/*.toml` are migrated too. Old keys are still read meanwhile, and
  `config get`/`config set` on an old key say where it went.
- **Settings window reorganised**: profile pages first, in sections (colours, text and cursor, inside the pane, background
  image, shell, scrolling, selection and clipboard, bell), then Window, General, Shortcuts with the leader key, Agents,
  Sessions, Broadcast, Links and hints, Drop-down window, Launcher and plugins, themes, "Create and import". A profile key is written into
  `profiles/NAME.toml` when that file exists (`config set` too). Every change applies at once; the settings read only when
  something starts say when they apply. The gutter, times and scroll bar toggles follow a reload that changes them.
- **Agent menu**: lists only the agents found, with their full path. They are searched in the login shell's `PATH` (read once
  in the background: Homebrew/Linuxbrew, nvm, mise set up in the shell files), termira's `PATH`, the directories named by the
  usual variables (`HOMEBREW_PREFIX`, `XDG_BIN_HOME`, `CARGO_HOME`, `PNPM_HOME`, `NPM_CONFIG_PREFIX`, `GOPATH`…) and
  `~/.local/bin`; no other directory is assumed. The agent runs with that same `PATH`. New: Kiro CLI, Antigravity CLI,
  Factory Droid, Cline, Augment, Kimi Code, Continue, Qoder CLI.

### Default value changes

Defaults checksum: `c8bf42ff83414ebc` (FNV-1a 64 of `defaults_v2.toml`).

1.6.2: new key `session.restore_cwd = false`. With `session.restore = true`, the restored panes start in their profile's
directory instead of their last one; set `restore_cwd = true` to keep the old behavior. No migration: the key is new, and only
a session restore is affected.

No value changed; the keys moved (`[appearance]` to `[window]` and to the profiles, `width`/`height` renamed), so the golden
file is now `defaults_v2.toml`.

## 1.4.0 (2026-12-07)

Added:
- Right-click → **Agent**: launch Claude Code, Codex CLI, Gemini CLI, OpenCode, Aider, Copilot CLI, Cursor Agent, Qwen Code,
  Amp, Goose or Crush (missing ones marked "not installed") in a split or a new tab; agent context, next waiting agent,
  worktrees, tracking switches and agent settings in the same menu (`docs/AGENTS.md`).

Fixed:
- CPU renderer on Wayland: the window is translucent too (own `ARGB8888` shared-memory presentation; softbuffer drew it opaque).
- macOS: with an opacity below 100 %, the title bar was fully transparent; it now takes the theme background at the window
  opacity, and the terminal background is composited premultiplied as Core Animation expects.
- Multiplexer daemon: two error messages were in French.
- X11 without `libxkbcommon-x11`: termira panicked at start; it now says which package to install, and the packages declare
  it (deb/rpm Recommends, Arch depends). Found in an Ubuntu 26.04 + XFCE virtual machine without GPU.

Removed: code kept only for tests or the GPU build is now compiled only there (no more `allow(dead_code)` without a reason).

## 1.3.1 (2026-12-06)

### New

- **GPU by default**: every package draws with the GPU (wgpu: Vulkan, then OpenGL ES; Metal on macOS); the CPU renderer takes
  over when no GPU is usable. termira draws on the GPU that drives the screen (on a machine with two GPUs it used to take the
  integrated one, whose frames had to be copied to the other); `appearance.gpu` chooses another (`integrated`, `discrete`,
  part of a name). `termira gpu` lists the GPUs, their API and whether the window can be translucent with each.
- **Window transparency that works**: `profiles.NAME.opacity` is a slider in Settings (*Window opacity*, on the profile page),
  applied while it is dragged and written once on release; actions `increase-opacity`, `decrease-opacity`, `reset-opacity`.
  Text stays opaque; cells with their own background colour too, unless `opacity_cells = true`. Below 85 % opacity the
  text contrast is raised automatically (4.5:1, 7:1 below 60 % without blur). Where the system cannot show a translucent
  window (NVIDIA driver on X11, OpenGL fallback, CPU renderer on Wayland), the setting says why.
- **Blur** through the standard Wayland protocol `ext-background-effect-v1` (KDE Plasma 6.7+, GNOME 51+, niri), KDE's own
  protocol otherwise, and macOS.

### Fixed

- Opacity between 82 % and 99 % showed an opaque window on every desktop: the GPU surface could get a 10-bit format whose
  alpha has only 2 bits (4 levels). termira now takes an 8-bit format, as Alacritty does.
- A translucent window was opaque with the GPU renderer, and twice as opaque as asked with the CPU one (the window background
  and each pane's background were stacked).

### Default value changes

- New keys `appearance.gpu = "auto"` and `profiles.*.opacity_cells = false` (behaviour unchanged for an opaque window).

## 1.3.0 (2026-12-04)

### New

- **WezTerm configuration import**: `termira config import wezterm [FILE]` reads `wezterm.lua` (found like WezTerm does:
  `$WEZTERM_CONFIG_FILE`, `~/.config/wezterm/wezterm.lua`, `~/.wezterm.lua`). termira embeds no Lua: the literal part of the
  file is translated — `config.KEY = VALUE` on the `wezterm.config_builder()` object or a returned table, font, size, colour
  scheme (when a built-in theme has the same name), `colors`, padding, opacity, tab bar, cursor, shell, environment, window
  size, leader key and `keys` (split, focus, resize, zoom, tabs, copy/paste, font size, search, scrolling...). Functions,
  `wezterm.on` handlers and `require`d modules are listed as not translated.
- **Import from the settings window**: Settings → "Profiles, themes, file" offers "Import from WezTerm / Alacritty / Ghostty /
  kitty / Terminator" for each configuration found where that terminal keeps it. Every converted value that differs from
  the defaults is written into `config.toml` (comments kept, previous file saved as `config.toml.bak-import-FORMAT`) and
  applied at once; the report of what has no equivalent goes to `imported-FORMAT.toml`.
- **Aider** joins the tracked agents (Claude Code, Codex, Gemini CLI, OpenCode): detected behind `python3 …/aider` or
  `uvx aider-chat`, blocked on its `(Y)es/(N)o … [Yes]:` questions, working while « Waiting for <model> » shows, idle at
  its `>` prompt. Patterns from Aider's source, not yet checked against a running Aider.

- **Agents page** in the settings window: the `agents.*` and `assistant.*` settings leave "General" for a page of their own.
- `docs/AGENTS.md`: how other terminals track agents (iTerm2, Warp, cmux, Ghostty, kitty) and a ready-made Claude Code
  hook configuration (`termira msg notice`), needed because Claude Code sends no OSC notification to a terminal it does not know.

### Fixed

- Settings window: a click in the search field closed the window (any click on an empty spot of the window did); only a
  click outside it or on `✕` closes it now.

## 1.2.0 (2026-12-03)

### New

- **Groups chosen from a list**: right click → Broadcast lists the existing groups (one click joins one), with "New group…",
  "Leave the group", "Group the tab" and "Group every pane"; the `group-pane` action opens the same list, filtered as you type,
  where a name not in the list creates the group. The name of a group never has to be typed again.
- **Settings window** (`ctrl+comma`, right click → Settings…): pages per section, per profile and per theme, check boxes,
  lists of values (themes, installed monospace fonts, profiles), numbers with `‹ ›` arrows, search across every page,
  shortcuts page, reset to the default value with `↺`. Replaces the flat list of the preferences.
- **Drag and drop with the mouse**: a pane dragged by its title bar is swapped with another pane (centre), placed beside it
  (edges, with a preview of the half it will take), moved into another tab (hovering a tab opens it) or a new tab (`+`), or
  dropped out of the window into a new window, its program and scrollback kept. A tab dragged out of the tab bar also opens
  in a new window. Where the platform tells window positions (X11, macOS), a drop on another termira window of the same
  process lands there. A drag starts after a few pixels, so a click on a title bar moves nothing.
- Right click → Pane → "Detach into a new window".

### Fixed

- **A CPU core busy while idle** on desktops running an input method (ibus, often started with AT-SPI): every frame sent the
  cursor position to the input method, which answered with an empty preedit, which asked for a new frame. The position is
  now sent only when it moves, and an unchanged preedit no longer redraws (measured: 96% of a core → 0% at idle).
- The accessibility server no longer asks for a redraw when no request is pending, and the agents sidebar refreshes once a
  second instead of on every wakeup.
- Settings window: the « 1–17 of 27 » counter no longer covers the last row; labels write acronyms in capitals (« UI font size »).

## 1.1.0 (2026-12-02)

Platforms: **Linux** (x86_64; packages: AppImage, Arch, `.deb`, `.rpm`, binary archive `.tar.gz`) and **macOS** (first version,
universal `Termira.app` / `.dmg`, Apple Silicon and Intel; verified on an Apple M3 Pro with macOS 27; built on a Mac). Windows is
not supported.

### macOS

- Text through CoreText + CoreGraphics (adapted from Alacritty's `crossfont`): SF Mono by default (all four styles), system
  fallback for CJK and symbols, colour emoji including flags, skin tones and ZWJ families; Apple's LastResort font is never used.
- GPU renderer through Metal (`renderer = "gpu"` or `auto`). Linux keeps Vulkan and GLES (NVIDIA, AMD, Intel).
- `.app` opened from the Finder or the Dock starts its shells in the home directory, with the login-shell `PATH`.
- Shell integration works with the system bash 3.2.
- Packaging: `packaging/macos/build.sh` builds a universal `Termira.app` and a `.dmg` (ad-hoc signature, not notarized:
  the first launch needs right-click → Open).

### New

- Key actions `split-right:COMMAND` and `split-down:COMMAND`: split the focused pane and run a command in the new pane, in the
  focused pane's directory (for example a coding assistant on the right).
- Binary archive `termira-<version>-x86_64-linux.tar.gz` with `install.sh` (user or system prefix, `--uninstall`).
- `termira.toml(5)` now lists the actions that take a parameter (`send:`, `spawn:`, `run:`, `split-right:`, `split-down:`,
  `table:`, `pop-table`).

### Fixes

- A combining accent whose ink starts left of the cell is centred on its letter.
- Colour emoji in Apple's `sbix` format are read; large font files are mapped in memory instead of being copied.
- bash integration: a `PROMPT_COMMAND` ending with `;` or `&` (for example `history -a; `) no longer gives a syntax error at
  every prompt.

### Default value changes

Defaults checksum: `a71cb8fe37ead1cf` (FNV-1a 64 of `defaults_v1.toml`; a test fails when the golden changes without this line being updated, so every default change is announced here).

None: this first published version sets the reference defaults (`crates/termira-config/tests/fixtures/defaults_v1.toml`).

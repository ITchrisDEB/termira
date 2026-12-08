# Release notes and default-value policy

**Default values are stable**: they are frozen by a test (`crates/termira-config/tests/fixtures/defaults_v1.toml`, compared with
`termira config show --effective` of an empty file). A change of default is therefore always deliberate: it fails this
test, and must come with a versioned migration (`version = N` in the file, backup `NAME.bak-vN` before rewriting) and a line
in the "Default value changes" section below. Added settings keep the previous behavior by default.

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

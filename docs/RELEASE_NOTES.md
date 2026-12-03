# Release notes and default-value policy

**Default values are stable**: they are frozen by a test (`crates/termira-config/tests/fixtures/defaults_v1.toml`, compared with
`termira config show --effective` of an empty file). A change of default is therefore always deliberate: it fails this
test, and must come with a versioned migration (`version = N` in the file, backup `NAME.bak-vN` before rewriting) and a line
in the "Default value changes" section below. Added settings keep the previous behavior by default.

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

Defaults checksum: `c1202c4756a0ceba` (FNV-1a 64 of `defaults_v1.toml`; a test fails when the golden changes without this line being updated, so every default change is announced here).

None: this first published version sets the reference defaults (`crates/termira-config/tests/fixtures/defaults_v1.toml`).

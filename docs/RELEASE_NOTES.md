# Release notes and default-value policy

**Default values are stable**: they are frozen by a test (`crates/termira-config/tests/fixtures/defaults_v1.toml`, compared with
`termira config show --effective` of an empty file). A change of default is therefore always deliberate: it fails this
test, and must come with a versioned migration (`version = N` in the file, backup `NAME.bak-vN` before rewriting) and a line
in the "Default value changes" section below. Added settings keep the previous behavior by default.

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

<h1 align="center">
  <img src="assets/logo.svg" alt="termira logo" width="112"><br>
  termira
</h1>

<p align="center">
  <b>A tiling terminal emulator, written in Rust.</b><br>
  Tabs, splits, several windows, input broadcast, persistent sessions, readable configuration —<br>
  with a core that depends only on <code>libc</code>.
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="docs/">Documentation</a>
</p>

<p align="center">
  <img src="docs/images/capture.png" alt="termira: three panes, two tabs, a broadcast group" width="860">
</p>

## About

termira takes what makes [Terminator](https://gnome-terminator.org/) strong — several terminals in one
window, split however you want, driven from the keyboard — and rewrites it **from scratch in Rust**, with no GTK or VTE, adding what
the Terminator, Alacritty, Ghostty and WezTerm communities have been asking for for years: search with every
result highlighted, keyboard selection, sessions that survive the window closing, configuration files
per profile, modal shortcuts, kitty-style hints.

Three principles guide the project:

1. **Rust only.** No native toolkit, no C or Zig library; the development tools are in the `xtask` crate. The only other
   files are the shell-integration scripts (they run inside the user's shell), the packaging scripts and one Python
   script kept as the source of a test font.
2. **As few dependencies as possible.** The terminal core (`termira-term`) depends only on `libc`. The useful code taken
   from Alacritty, from `vte` and from `portable-pty` is **copied into the repository** with its license, not added as a dependency.
3. **Traceability.** Every taken file is listed in [`VENDORED.md`](VENDORED.md) with its original commit, its license and
   our modifications.

## Features

| | |
|---|---|
| **Layout** | Tabs, nested splits with the mouse or the keyboard, movable separators, pane zoom, drag and drop of panes by their title (swap, split beside another pane, into another tab or a new tab, out of the window into a new window), reorder tabs with the mouse and drag one out into a new window, named layouts in files |
| **Windows** | **Several windows in a single process** (shared fonts: about 8 MiB per added window); **detachable tab or pane** into a new window, with its running programs and scrollback (drag it out of the window, or `ctrl+shift+alt+t`) |
| **Grouped input** | Pane groups chosen from a list (right click → Broadcast, or `group-pane`: no name to type again), broadcast to all / to the tab / to the group with a permanent indicator, a single send per pane, confirmation before a multi-line paste |
| **Text** | Search with **every result highlighted** (text or regex), selection **from the keyboard** (vi mode), hints (URL, emails, `file:line`, git hashes, OSC 8 links, custom rules), copy of the last command's output |
| **Shell** | OSC 133 / OSC 7 integration with the **command line** of each block, tested on a real PTY on **bash, zsh, fish, nushell, elvish and xonsh**; prompt-to-prompt jump, new pane in the same directory |
| **Unicode** | Character widths measured by `ucs-detect` (100% on the sample), **color emoji** (Noto Color Emoji: flags, families, skin tones), enlarged text (OSC 66), bidirectional text |
| **Compatibility** | `vttest` pass (**VT52** mode, **double width and double height**, character sets, DA1/DA3/DECREQTPARM/DSR replies), Kitty keyboard protocol, Kitty / Sixel / iTerm2 images, file transfer over the TTY |
| **Sessions** | **Persistent** terminals: a daemon keeps the shell when the window closes, restore reattaches it with its history; also works over `ssh -t` |
| **Connections** | SSH and SFTP through the system's **native** programs (`ssh`, `sftp`: keys, agent, `ProxyJump` and `~/.ssh/config` as they are), serial port, terminfo install on a remote host |
| **Ergonomics** | Command palette, launcher (commands, hosts from `~/.ssh/config`, layouts), *leader* key and modal key tables, chained shortcuts (`ctrl+a>c`), clipboard history, rich copy (`copy-html` / `copy_rich`: plain text + styled `text/html`), automatic light/dark theme, guaranteed minimum contrast, background image (PNG/JPEG, theme packs) |
| **Control** | `termira msg …`: list, split, send text, read a pane's screen, open a window, run an action, over a Unix socket; MCP server for agents |
| **Agents** | Right click → Agent launches the agents found on the machine (Claude Code, Codex, Gemini, Kiro, Copilot, Cursor, OpenCode, Aider and more, searched in the login shell's `PATH`); per-pane state for Claude Code, Codex, Gemini CLI, OpenCode and Aider (opt-in), notifications, git worktrees per task |
| **Accessibility** | AT-SPI written by hand: text, cursor, states, selection and focus readable by screen readers |
| **Memory** | Compacted scrollback: about **160 bytes per line** instead of 4,850 (−97%); application at idle: **90 MiB and 0% CPU** |
| **Rendering** | **GPU** (wgpu: Vulkan, then OpenGL ES on Linux, Metal on macOS) on the GPU that drives the screen; CPU renderer when no GPU is usable. Translucent window with an opacity slider, blur, contrast raised automatically |
| **Settings** | A settings window (`ctrl+comma` or right click → Settings…): pages, check boxes, lists, `‹ ›` arrows, search, agents, shortcuts, import from WezTerm, Alacritty, Ghostty, kitty or Terminator; every change written into the file with its comments kept |

The default shortcuts follow Terminator's when possible: [`docs/KEYBINDINGS.md`](docs/KEYBINDINGS.md)
(all reconfigurable, several keys per action).

## Screenshots

<p align="center">
  <img src="docs/images/groups.png" alt="Group picker: existing groups in a list, a new name creates one" width="860"><br>
  <em>Broadcast groups are picked from a list (<code>ctrl+shift+f9</code> or right click → Broadcast); typing a new name creates one.</em>
</p>

<p align="center">
  <img src="docs/images/settings.png" alt="Settings window: pages on the left, a control per setting" width="860"><br>
  <em>The settings window: one page per section, profile and theme, a control per setting, search across every page.</em>
</p>

## Installation

Requirements: a recent Rust toolchain (`rustup`), a Wayland or X11 display server.

```sh
git clone https://github.com/ITchrisDEB/termira.git
cd termira
cargo build --release -p termira            # binary: target/release/termira
cargo run -p xtask -- install /usr/local          # binary, manual pages, completions, .desktop
```

The GPU renderer is built by default (`--no-default-features` builds the CPU renderer only). `termira gpu` lists the GPUs and whether the window can be translucent with each.

**AppImage** (any distribution with glibc 2.36 or newer; needs a monospace font on the host): `packaging/appimage/build.sh`, see [`docs/PACKAGING.md`](docs/PACKAGING.md).

**Arch Linux**: `packaging/arch/PKGBUILD` (and `termira-git`), built with `packaging/arch/build.sh`; not on the AUR yet.

**macOS** (Apple Silicon and Intel, built on a Mac): `FEATURES=gpu sh packaging/macos/build.sh` gives a universal `Termira.app` and a `.dmg`
(ad-hoc signature, not notarized: the first launch needs right-click → Open). Text through CoreText, GPU through Metal; see [`docs/MACOS.md`](docs/MACOS.md).

**Optional** external tools: `fc-match` (font choice), a bitmap emoji font (Noto Color Emoji),
`wl-clipboard` or `xclip` (system clipboard), `xdg-open` (open links), `ssh` and `sftp` (connections).

## Getting started

```sh
termira                                   # one window
termira -l dev                            # a layout from the configuration
termira --persistent                      # shells that survive the window closing
termira --restore                         # find the previous session again, history included
termira config init                       # writes a commented config.toml
termira config import terminator > ~/.config/termira/config.toml
termira config import wezterm             # TOML of ~/.config/wezterm/wezterm.lua on stdout, report on stderr
eval "$(termira shell-integration bash)"  # prompts, current directory, last output (bash, zsh, fish;
                                                # nushell, elvish and xonsh are injected automatically)

termira msg new-window                    # one more window, in the same process
termira msg action detach-tab             # move the active tab out into its own window
termira msg split vertical --cmd htop
termira msg send-text --in-group web -n 'systemctl status nginx'
termira msg get-text --pane 3 --lines 50
termira keeper list                       # persistent sessions
```

A few shortcuts: `Ctrl+Shift+E` / `O` split, `Ctrl+Shift+T` tab, `Alt+←↑↓→` change pane,
`Alt+A` / `G` / `O` broadcast, `Ctrl+Shift+F` search, `Ctrl+Shift+K` keyboard selection, `Ctrl+Shift+U` hints,
`Ctrl+Shift+.` command palette, `F1` shortcut list.

Everything is documented in the manual pages: `man termira`, `man termira.toml`, and one page per
subcommand (`man termira-msg-split`…).

## Configuration

One TOML file, strict (an unknown key is an error with its line), hot-reloaded, with files to drop alongside:

```
~/.config/termira/
├── config.toml           main file (include = ["other.toml"])
├── keybindings.toml      shortcuts
├── profiles/prod.toml    one profile per file, with  extends = "default"
├── themes/nord.toml      one theme per file
└── layouts/dev.toml      one layout per file
```

```toml
# profiles/prod.toml
extends = "default"
dark_theme = "high-contrast"     # colours, font, margins, background image: all per profile
light_theme = "high-contrast"
persistent = true          # the shell survives the window closing
minimum_contrast = 4.5

# config.toml
[leader]
key = "ctrl+a"
[keybindings]
"send:ls -la\n" = ["leader+l"]      # type text
"spawn:htop"    = ["leader+h"]      # open a tab
"table:resize"  = ["leader+r"]      # enter a key table
"new-tab"       = ["ctrl+a>c"]      # chained shortcut (ctrl+a, then c)
```

**Every option** (174 settings, 136 actions with their default shortcuts, built-in themes) is listed in
[`docs/OPTIONS.md`](docs/OPTIONS.md) (and [`docs/THEMES.md`](docs/THEMES.md) for a step-by-step custom theme), generated from the schema; the same content is in `man termira.toml` and in
[`docs/config.schema.json`](docs/config.schema.json). Sections: general, window (renderer, tab bar, dividers, size), profiles
(everything drawn in a pane: light/dark themes, font, size 10 pt by default, cursor, opacity, contrast, margins, scroll bar,
background image, scrolling, shell…), colors and themes, shortcuts (`[keybindings]`,
modal tables, `leader`, chains `ctrl+a>c`), broadcast, sessions, hints, drop-down window, layouts, launcher, agents.
See [`docs/CONFIG.md`](docs/CONFIG.md) for the examples. `termira config validate` validates, `config show --effective` shows the effective
configuration, `config import <format>` converts an Alacritty, Ghostty, kitty, iTerm2, Terminator or WezTerm configuration.

## Architecture

A Cargo workspace; each crate has a role, each file stays readable.

| Crate | Role | Dependencies |
|---|---|---|
| [`termira-term`](crates/termira-term) | Core: VT parser, grid, compacted scrollback, selection, vi mode, PTY, search, hints, keyboard/mouse, persistent session | `libc` |
| [`termira-vte`](crates/termira-vte) | VT escape-sequence parser and ANSI handler (adapted from `vte`), re-exported as `termira_term::vte` | none |
| [`termira`](crates/termira) | Application: windows (`Multi`), rendering, input, panes | `winit`, `softbuffer`, `fontdue` |
| [`termira-layout`](crates/termira-layout) | Tree of tabs and splits, navigation, declarative layouts | — |
| [`termira-config`](crates/termira-config) | Configuration, profiles, themes, shortcuts, import from other terminals | `termira-toml` |
| [`termira-cli`](crates/termira-cli) · [`termira-args`](crates/termira-args) | Command line, manual pages, completions | — |
| [`termira-ipc`](crates/termira-ipc) · [`termira-api`](crates/termira-api) | Control protocol (`msg`), rich API and MCP server | `termira-json` |
| [`termira-toml`](crates/termira-toml) · [`termira-json`](crates/termira-json) | Parsing and writing of TOML (comments kept) and of JSON | — |
| [`termira-font`](crates/termira-font) | TrueType fonts, rasterization, OpenType ligatures, color emoji bitmaps | — |
| [`termira-unicode`](crates/termira-unicode) | Grapheme clusters, width, bidirectional text (Unicode 18) | — |
| [`termira-gfx`](crates/termira-gfx) | Images: PNG, Kitty, Sixel, iTerm2 | — |
| [`termira-blocks`](crates/termira-blocks) | Command blocks: copy, search, fold, export | `termira-term` |
| [`termira-shell`](crates/termira-shell) | Integration of the 6 shells (scripts, injection, detection) and terminfo | — |
| [`termira-mux`](crates/termira-mux) | Multiplexer daemon: persistent sessions, SSH domains | `libc`, `termira-term` |
| [`termira-tmux`](crates/termira-tmux) | tmux control mode | — |
| [`termira-xfer`](crates/termira-xfer) | File transfer over the TTY (OSC 5113) | — |
| [`termira-conn`](crates/termira-conn) | Connections: reading of `~/.ssh/config`, safe `ssh` line, serial port | `libc` |
| [`termira-agent`](crates/termira-agent) | Agent state, notifications, git worktrees, audit log | — |
| [`termira-a11y`](crates/termira-a11y) | AT-SPI accessibility (D-Bus written by hand) | — |
| [`termira-conformance`](crates/termira-conformance) | VT conformance suites and fuzzers | — |
| [`xtask`](crates/xtask) | Development tools: check of taken code, manual, install, screenshots | — |

Detail of the dependencies and of what remains to replace: [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).

## Documentation

| | |
|---|---|
| [`docs/ROADMAP.md`](docs/ROADMAP.md) · [`docs/COMMUNITY.md`](docs/COMMUNITY.md) | What comes next; each feature tied to requests from other terminals' communities |
| [`docs/THEMES.md`](docs/THEMES.md) | **Creating a custom theme**: complete example, every variable, file names and locations |
| [`docs/OPTIONS.md`](docs/OPTIONS.md) | **Every option**: settings, actions and shortcuts, themes |
| [`docs/CONFIG.md`](docs/CONFIG.md) | Configuration files, profiles, GPU |
| [`docs/KEYBINDINGS.md`](docs/KEYBINDINGS.md) | Every action and its shortcuts |
| [`docs/CONFORMANCE.md`](docs/CONFORMANCE.md) | VT conformance, `vttest`, `ucs-detect`, fuzzing |
| [`docs/PERF.md`](docs/PERF.md) | Throughput, rendering, memory and load measurements |
| [`docs/SHELLS.md`](docs/SHELLS.md) | Integration of the 6 shells and what was tested |
| [`docs/SHARING.md`](docs/SHARING.md) · [`docs/MUX.md`](docs/MUX.md) · [`docs/BLOCKS.md`](docs/BLOCKS.md) · [`docs/AGENTS.md`](docs/AGENTS.md) · [`docs/TMUX.md`](docs/TMUX.md) | Daemon, command blocks, agents, tmux |
| [`docs/ASSISTANT.md`](docs/ASSISTANT.md) · [`docs/IDEAS.md`](docs/IDEAS.md) | Optional assistant (off by default), ideas list |
| [`docs/CONNECTIONS.md`](docs/CONNECTIONS.md) · [`docs/API.md`](docs/API.md) · [`docs/SECURITY.md`](docs/SECURITY.md) | Connections, control API, security |
| [`docs/FONTS.md`](docs/FONTS.md) · [`docs/UNICODE.md`](docs/UNICODE.md) · [`docs/GRAPHICS.md`](docs/GRAPHICS.md) · [`docs/KITTY_EXTENSIONS.md`](docs/KITTY_EXTENSIONS.md) | Fonts, Unicode and emoji, images, Kitty extensions |
| [`docs/ACCESSIBILITY.md`](docs/ACCESSIBILITY.md) | Accessibility (AT-SPI) |
| [`docs/PACKAGING.md`](docs/PACKAGING.md) | AppImage and packages |
| [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md) · [`VENDORED.md`](VENDORED.md) | Dependencies and taken code |

## Contributing

The repository is on [GitHub](https://github.com/ITchrisDEB/termira). Before proposing a change:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p xtask -- check-vendored     # headers of taken code
cargo deny check                         # licenses and security advisories
```

No GPL code must enter the repository (Terminator, kitty, iTerm2: ideas only). Every file taken from another
project keeps its license header and gets a line in `VENDORED.md`.

## License

[MIT](LICENSE). Code taken from [Alacritty](https://github.com/alacritty/alacritty) (Apache-2.0), from
[`vte`](https://github.com/alacritty/vte) (Apache-2.0 or MIT) and from [`portable-pty`](https://github.com/wezterm/wezterm)
(MIT) keeps its original license: see [`NOTICE`](NOTICE), [`VENDORED.md`](VENDORED.md) and
[`THIRD_PARTY_LICENSES`](THIRD_PARTY_LICENSES). This is not legal advice.

Thanks to the projects that served as reference: Alacritty, Ghostty, WezTerm, Terminator, kitty, foot, Zellij and the two
experimental `terminator-rust` projects.

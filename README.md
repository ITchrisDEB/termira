<h1 align="center">
  <img src="assets/logo.svg" alt="termira logo" width="112"><br>
  termira
</h1>

<p align="center">
  <b>A tiling terminal emulator, written in Rust.</b><br>
  Tabs, splits, several windows, input broadcast, persistent sessions, readable configuration —<br>
  with a core that depends only on <code>libc</code>.<br>
  Packages for Debian/Ubuntu, Fedora, Arch Linux, AppImage, macOS and FreeBSD in every <a href="https://github.com/ITchrisDEB/termira/releases/latest">release</a>.
</p>

<p align="center">
  <a href="https://github.com/ITchrisDEB/termira/releases/latest">Download</a> ·
  <a href="#features">Features</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="docs/">Documentation</a>
</p>

<p align="center">
  <img src="docs/images/capture.png" alt="termira: three panes, two tabs, a broadcast group" width="860">
</p>

## About

termira keeps what makes [Terminator](https://gnome-terminator.org/) strong (many terminals in one window, split
however you want, driven from the keyboard) and rewrites it **from scratch in Rust**, without GTK or VTE. It adds what
users of Terminator, Alacritty, Ghostty and WezTerm keep asking for: search with every result highlighted, keyboard
selection, sessions that survive the window closing, per-profile configuration files, modal shortcuts, hints.

- **Rust only**: no native toolkit, no C library.
- **Few dependencies**: the terminal core depends only on `libc`; code taken from Alacritty, `vte` and `portable-pty`
  is copied into the repository with its license.
- **Traceable**: every taken file is listed in [`VENDORED.md`](VENDORED.md) with its origin and our changes.

## Features

| | |
|---|---|
| **Layout** | Tabs, nested splits, movable separators, pane zoom, drag and drop of panes and tabs with the mouse, named layouts |
| **Windows** | Several windows in one process (about 8 MiB each); detach a tab or pane into a new window with its programs |
| **Grouped input** | Broadcast to all panes, the tab or a group, with an indicator and a paste confirmation |
| **Text** | Search with every result highlighted, keyboard selection (vi mode), hints (URLs, `file:line`, git hashes…) |
| **Shell** | OSC 133 / OSC 7 integration for bash, zsh, fish, nushell, elvish and xonsh; jump between prompts |
| **Unicode** | Accurate character widths, color emoji, bidirectional text |
| **Compatibility** | `vttest` pass, Kitty keyboard protocol, Kitty / Sixel / iTerm2 images |
| **Sessions** | Persistent terminals: the shell survives the window closing, also over `ssh -t` |
| **Connections** | SSH and SFTP through the system's `ssh` / `sftp`, serial port |
| **Ergonomics** | Command palette, launcher, leader key and modal shortcuts, clipboard history, light/dark theme, background image |
| **Control** | `termira msg …` over a Unix socket; MCP server for agents |
| **Agents** | Launches the coding agents found on the machine (Claude Code, Codex, Gemini…), per-pane state, notifications |
| **Accessibility** | AT-SPI: readable by screen readers |
| **Memory** | About 160 bytes per scrollback line; 90 MiB and 0% CPU at idle |
| **Rendering** | GPU (Vulkan, OpenGL ES, Metal) with a CPU fallback; translucent window, blur |
| **Titles** | Templates for pane and tab titles and an optional status bar (colours, clickable zones): directory, git branch, exit code, host, time… |
| **Scripts** | Sandboxed Rhai plugins reacting to panes, directories, ssh and output; tools in a split, tab or floating pane; automatic profiles by host, OS, day and hour |
| **Settings** | Settings window (`ctrl+comma`) with search; import from WezTerm, Alacritty, Ghostty, kitty or Terminator |

<p align="center">
  <img src="docs/images/demo.gif" alt="termira in action: splits, renaming a pane, moving panes with the mouse, resizing, zoom, broadcast, tabs" width="860"><br>
  <em>Splits, renaming a pane, dragging panes by their title with the mouse (split beside another pane or swap), resizing, zoom, broadcast to every pane, renamed tabs.</em>
</p>

<p align="center">
  <img src="docs/images/settings-1.6.png" alt="Settings window: pages on the left, a control per setting" width="860"><br>
  <em>The settings window: one page per section, a control per setting, search across every page.</em>
</p>

## Installation

**Every release ships ready-to-install packages**: a `.deb` for Debian and Ubuntu, an `.rpm` for Fedora and the
RHEL family, a package for Arch Linux, an AppImage and a binary archive for any other Linux distribution, a
`.dmg` for macOS and a `.pkg` for FreeBSD. No Rust toolchain is needed to install them.

Download the file for your system from the [latest release](https://github.com/ITchrisDEB/termira/releases/latest)
(`SHA256SUMS` lists the checksums). Linux packages are x86_64 and need glibc 2.36 or newer (Debian 12, Ubuntu 22.10, Fedora 37 and later).

| System | File | Install |
|---|---|---|
| Debian, Ubuntu | `termira_<version>-1_amd64.deb` | `sudo apt install ./termira_*_amd64.deb` |
| Fedora, RHEL family | `termira-<version>-1.fc43.x86_64.rpm` | `sudo dnf install ./termira-*.x86_64.rpm` |
| Arch Linux | `termira-<version>-1-x86_64.pkg.tar.zst` | `sudo pacman -U termira-*-x86_64.pkg.tar.zst` |
| Any Linux | `termira-<version>-x86_64.AppImage` | `chmod +x termira-*.AppImage && ./termira-*.AppImage` |
| Any Linux | `termira-<version>-x86_64-linux.tar.gz` | extract, then `./install.sh` (in `~/.local`, no root) |
| macOS (Apple Silicon and Intel) | `Termira-<version>.dmg` | open it and drag Termira into Applications |
| FreeBSD 14 (amd64) | `termira-<version>-x86_64-freebsd.pkg` | `sudo pkg add ./termira-*-x86_64-freebsd.pkg` (dependencies: [`docs/FREEBSD.md`](docs/FREEBSD.md)) |

**With Homebrew** (macOS and Linux), from the [termira tap](https://github.com/ITchrisDEB/homebrew-termira):

```sh
brew tap ITchrisDEB/termira                      # add the tap (once)
brew install ITchrisDEB/termira/termira          # command line binary, built from source
brew install --cask ITchrisDEB/termira/termira   # macOS app
xattr -dr com.apple.quarantine /Applications/Termira.app   # macOS app: once after each install or upgrade
```

The macOS build is signed ad hoc, not notarized: the first time, right-click the app → **Open**.
The AppImage needs a monospace font on the host.

**From source** (Rust toolchain from `rustup`, Wayland or X11):

```sh
git clone https://github.com/ITchrisDEB/termira.git && cd termira
cargo build --release -p termira               # target/release/termira
cargo run -p xtask -- install /usr/local       # binary, man pages, completions, .desktop
```

Building the packages yourself: [`docs/PACKAGING.md`](docs/PACKAGING.md), for macOS [`docs/MACOS.md`](docs/MACOS.md) and for
FreeBSD [`docs/FREEBSD.md`](docs/FREEBSD.md).

Optional tools: `fc-match` (font choice), Noto Color Emoji, `wl-clipboard` or `xclip` (clipboard), `xdg-open` (links),
`ssh` and `sftp` (connections).

## Getting started

```sh
termira                                   # one window
termira -l dev                            # a layout from the configuration
termira --persistent                      # shells that survive the window closing
termira config init                       # write a commented config.toml
termira config import terminator > ~/.config/termira/config.toml

termira msg split vertical --cmd htop     # control a running instance
termira msg send-text --in-group web -n 'systemctl status nginx'
```

Main shortcuts (Terminator's when possible, all reconfigurable):

| | |
|---|---|
| `Ctrl+Shift+E` / `Ctrl+Shift+O` | Split left/right, top/bottom |
| `Ctrl+Shift+T` | New tab |
| `Alt+←↑↓→` | Move between panes |
| `Ctrl+Shift+Z` | Zoom the pane |
| `Ctrl+Shift+F2` / `Ctrl+Shift+F3` | Rename the pane / the tab |
| `Alt+A` / `Alt+G` / `Alt+O` | Broadcast to all / to the group / stop |
| `Ctrl+Shift+F` | Search |
| `Ctrl+Shift+.` | Command palette |
| `Ctrl+,` | Settings |
| `F1` | Every shortcut |

The full list is in [`docs/KEYBINDINGS.md`](docs/KEYBINDINGS.md); the manual pages are `man termira` and `man termira.toml`.

## Configuration

One TOML file, strict (an unknown key is reported with its line) and reloaded live, with optional files alongside:

```
~/.config/termira/
├── config.toml           main file
├── keybindings.toml      shortcuts
├── profiles/prod.toml    one profile per file (extends = "default")
├── themes/nord.toml      one theme per file
└── layouts/dev.toml      one layout per file
```

```toml
[leader]
key = "ctrl+a"

[keybindings]
"send:ls -la\n" = ["leader+l"]      # type text
"spawn:htop"    = ["leader+h"]      # open a tab
"new-tab"       = ["ctrl+a>c"]      # chained shortcut
```

Every option, action and theme is listed in [`docs/OPTIONS.md`](docs/OPTIONS.md) and in `man termira.toml`;
examples in [`docs/CONFIG.md`](docs/CONFIG.md), custom themes in [`docs/THEMES.md`](docs/THEMES.md).
`termira config validate` checks the file, `termira config import <format>` converts an Alacritty, Ghostty, kitty,
iTerm2, Terminator or WezTerm configuration.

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

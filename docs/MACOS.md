# macOS

**Status: built, tested and run on a real Mac** (MacBook Pro `Mac15,6`, Apple M3 Pro, arm64, macOS 27.0.1 build 26A434; Rust 1.100.0;
2026-12-02). `cargo build --release`, `cargo clippy --workspace --all-targets -D warnings` (with and without `gpu`) and `cargo test --workspace`
pass on that Mac. Interactive checks are listed below with their result; "not tried" means exactly that.

### Checked on the Mac

| Check | Result |
|---|---|
| Window opens, zsh starts (`zsh -l`), user's prompt (conda + powerline theme), Retina rendering sharp | OK (seen on screen) |
| `PATH` from a `.app` opened through LaunchServices (`open Termira.app`, same bare environment as the Finder) | OK: full user `PATH` (login shell) |
| Start directory of the `.app` | was `/`, fixed: `~` |
| Colours (`ls -G`), UTF-8 / wide characters, `top`, splits side by side and stacked (through `termira msg`) | OK |
| `termira --version` → `termira 1.0.0`; `man ./man/termira.1`, `man ./man/termira.toml.5` | OK (`MANPATH=man` does not work: `man/` has no `man1/`/`man5/` subfolders) |
| Config path | `~/.config/termira/config.toml` (`termira config path`) |
| GPU build, `renderer = "gpu"` / `"auto"` | OK on Metal after enabling wgpu's `metal` feature (it panicked before): "GPU renderer on Apple M3 Pro", same grid as the software renderer (104×35) |
| `FEATURES=gpu packaging/macos/build.sh` (universal) | OK: one `Termira.app` (x86_64 + arm64, `lipo`) with the GPU renderer, valid ad-hoc signature (`codesign -vv`), `Termira-1.6.0.dmg` laid out (background, app and `Applications` link side by side), no personal path in its `.DS_Store` |
| Keyboard shortcuts (Cmd+C/V/T/D/W/Q/,/F/+/-), Option as Alt, clipboard with another app, context menu, fast window resize, hints opening a link, Dock icon, Finder first launch (right click → Open) | not tried (needs a person at the keyboard) |

| Text: SF Mono regular/bold/italic/bold italic, combining accents, `漢字 あ 한`, `⎈ ⌘ ▶ ∑`, emoji 😀 🚀 ❤️ 🇫🇷 👍🏽 👨‍👩‍👧 | OK, software and Metal, without fontconfig in `PATH` (as from the Finder) |
| Memory (footprint) at idle / after CJK + emoji | ~110–120 MB (was 175 MB idle and up to 991 MB with fontdue reading whole fallback fonts) |
| Light/dark: `color_mode = "auto"` while macOS switches appearance | OK: the theme follows at once |

### Found on the Mac

- `/bin/bash` is 3.2: no `[[ -v ]]` (fixed in `bash.bash`) and no `PS0` (bash ≥ 4.4), so bash 3.2 gets A/B marks, OSC 7 and the title,
  but no C/D marks (no command line, no exit status). The marks tests skip bash < 4.4. Install a recent bash for full integration.
  readline 5.2 does not bind Ctrl+arrows (`\e[1;5D`): bind them in `~/.bashrc`, as for zsh.
- `$TMPDIR` (`/var/folders/…`) and `/tmp` are links into `/private`: the transfer policy now accepts both forms.
- A daemon pane's descendants (agent recognition after reattach) are read with libproc (`proc_listallpids`, `PROC_PIDTBSDINFO`).
- A `tic` from conda/miniconda (ncurses 6.4) crashes (SIGSEGV) when it reads the source from stdin: `termira terminfo install` and the
  terminfo tests then fail; `/usr/bin/tic` works. The error now shows the exit status.
- Fonts: the first run picked Andale Mono (conda's `fc-match monospace`), with no bold or italic; Apple Color Emoji (`sbix`, 190 MB) was
  read whole, not drawn, and kept in memory; Apple's LastResort, once taken as a fallback, answered `?` for every later character;
  combining accents of SF Mono landed on the previous cell (no GPOS anchors). All fixed (CoreText engine, sbix in termira-font,
  mapped font files, mark centring).
- A program that detaches itself from a pane (e.g. `eval $(ssh-agent -s)` in `.zshrc`) stays in the app's process coalition: after Cmd+Q the
  Dock keeps showing Termira ("exited-with-subordinates") until that program ends. Not specific to termira.

## What is adapted

| Area | macOS behaviour (code) |
|---|---|
| PTY | `libc::openpty` as on Linux (BSD prototype with mutable pointers, `crates/termira-term/src/pty/pty_unix.rs`); `pipe2` replaced by `pipe` + `FD_CLOEXEC`; no `/proc`: process name (`proc_name`), command line (`sysctl KERN_PROCARGS2`) and cwd (`proc_pidinfo PROC_PIDVNODEPATHINFO`) |
| Window / rendering | `winit` + `softbuffer` (Cocoa); no Wayland/X11 class names; Option acts as Alt (`OptionAsAlt::Both`) |
| Shell | always started as a login shell (`-l`), like Terminal.app: a `.app` launched from Finder gets the bare launchd environment, and only a login shell reads `/etc/paths` (path_helper) and `~/.zprofile`. zsh is the macOS default; integration uses the same `ZDOTDIR` mechanism as Linux |
| Directories | XDG kept: `~/.config/termira`, `~/.local/state/termira` (`XDG_*` honoured). `~/Library/Application Support` is not used |
| Clipboard | `arboard` (NSPasteboard), text and HTML. No primary selection: selection copy stays in-process and never overwrites the pasteboard |
| Fonts | `monospace` = **SF Mono** (the four styles inside Terminal.app), found by scanning the Apple font folders (Terminal.app resources, `/System/Library/Fonts`, `Supplemental`, `/Library/Fonts`, `~/Library/Fonts`) before `fc-match` (a fontconfig from conda/Homebrew answers with any font). Drawing goes through **CoreText + CoreGraphics** (`font_coretext.rs`, default engine on macOS, as Alacritty, kitty and Ghostty): fallback of a missing character by `CTFontCreateForString` (LastResort refused), colour emoji and their sequences (flags, skin tones, ZWJ families) laid out by `CTLine`. No fontconfig needed. `text_engine = "cosmic"` still selects cosmic-text |
| Opening links / config | `open` instead of `xdg-open` (setting `hints.opener` still wins) |
| Serial ports | speeds above 230400 baud via `IOSSIOSPEED`; `termios2` is Linux-only |
| Mux | peer uid through `getpeereid` (no `SO_PEERCRED`) |
| Accessibility | AT-SPI is Linux-only; abstract D-Bus sockets are refused. No VoiceOver support |

## Default keys (Cmd = `super`)

Added to the common defaults (`apply_macos` in `crates/termira-config/src/keys.rs`; the uniqueness logic is unit-tested on Linux):
Cmd+C/V copy/paste, Cmd+A select all, Cmd+T new tab, Cmd+N new window, Cmd+W close pane, Cmd+Shift+W close tab, Cmd+F search,
Cmd+K clear scrollback, Cmd+Q quit, Cmd+D / Cmd+Shift+D split (side by side / stacked), Cmd+1..9 go to tab, Cmd+Shift+[ / ] previous/next tab,
Cmd+[ / ] previous/next pane, Cmd++ / - / 0 font size, Cmd+, preferences, Cmd+Ctrl+F full screen, Cmd+Shift+P command palette.
The group/number chords that used `super+g/t/1/0` move to `super+ctrl+...` on macOS. The Ctrl+Shift defaults stay available.

## Packaging

`packaging/macos/build.sh [universal|native]` (universal by default: one binary for arm64 and x86_64, merged by `lipo` next to the bundle,
not over `target/release/termira`) builds `Termira.app` (Info.plist, `.icns` from `data/icons` via `iconutil`, completions, man pages,
ad-hoc `codesign`) and `Termira-<version>.dmg`. `FEATURES=gpu` adds the GPU renderer (Metal), which `renderer = "auto"` then uses.
The disk image is laid out by `create-dmg` (MIT, `brew install create-dmg`, as an external tool): 660×420 window,
`dmg-background.png` + `@2x` merged into a Retina TIFF by `tiffutil`, app on the left, `Applications` link on the right. The Finder
layout (`.DS_Store`) records the path of the intermediate image, so build from a folder whose path holds no user name
(`/Users/Shared/termira-build`): the script refuses an image whose `.DS_Store` names a home folder or the build user.
Adapted from Alacritty's `Makefile` and `Info.plist` (Apache-2.0, see `VENDORED.md`); WezTerm's `ci/deploy.sh` was the second reference.
No Developer ID signature, no notarization: Gatekeeper will require "Open anyway".

There is no macOS CI yet: the script is run by hand on a Mac.

## Homebrew

`packaging/homebrew/` holds a formula that builds from source. A cask would install `Termira-<version>.dmg` (artifact `Termira.app`,
bundle id `org.termira.termira`); a formula would build with `cargo install --path crates/termira`. The cask needs the `.dmg` published at a
stable URL with its sha256, which requires a release built on a Mac.

## Known gaps

GPU: only an Apple GPU was tried; AMD/Intel (Intel Macs, low-power adapter preferred on dual-GPU machines) go through the same Metal backend, untested. No Touch Bar, native tabs, Services or Dock menu. No `TERM_PROGRAM` check on a real shell.
Text: Apple's font smoothing (`AppleFontSmoothing`) is not reproduced (grey antialiasing only); the `cosmic` engine
(`text_engine = "cosmic"`) keeps its own fallback and does not use CoreText; no code ligatures with SF Mono (it has none; CFF fonts are not read by `termira-font`).
Not tried on the Mac: session restore at start-up (`session.restore = true`), command palette (Cmd+Shift+P).
Cmd+Q / menu bar integration is whatever winit gives by default.

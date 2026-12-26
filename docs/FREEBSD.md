# FreeBSD

**Status: built, tested and run on FreeBSD 14.5-RELEASE (amd64)**, in a virtual machine (2 cores, 4 GB, no GPU), Rust 1.100.0,
2026-12-24. `cargo build --release` and `cargo test --release --workspace` pass there. Checks are listed below with their result;
"not tried" means exactly that.

## Install

Download `termira-<version>-x86_64-freebsd.pkg` from the release (`SHA256SUMS` lists the checksums), then:

```sh
sudo pkg install vulkan-loader libxkbcommon wayland fontconfig   # the libraries termira loads
sudo pkg add ./termira-*-x86_64-freebsd.pkg
sudo pkg delete termira                                          # uninstall
```

The package is for FreeBSD 14 on amd64 (`FreeBSD:14:amd64`). It installs under `/usr/local`: the binary, the man pages, the
`.desktop` entry and icons, the bash/zsh/fish/elvish completions, the compiled terminfo entry `termira`
(`/usr/local/share/terminfo`) and its source, and the licences. A monospace font is needed (for example `pkg install dejavu`).
termira needs a Wayland compositor (Sway, KDE Plasma, Hyprland…) or an X11 session.

From source: Rust 1.100 or newer (rustup; the `lang/rust` package was 1.98 when checked, too old) and `pkg install pkgconf`, then
`cargo build --release -p termira`.

## Checked on FreeBSD

| Check | Result |
|---|---|
| `cargo test --release --workspace` | all green (after the fixes below) |
| Binary dependencies | only `libc.so.7`, `libutil.so.9`, `libthr.so.3`, `libgcc_s.so.1`, `libm.so.5`; the windowing, keyboard and Vulkan libraries are loaded at run time |
| Window under Sway (headless backend, pixman), software renderer | OK: prompt, colours, `top`; the VM has no GPU, so `renderer = "auto"` falls back to software without an error |
| Tab title template `{index}: {cwd}`, status bar with `{user}`, `{host}`, `{cwd}`, `{profile}`, `{time}` | OK (seen on a screenshot) |
| Pane title following the running program (`top — termira`) | OK: the process name comes from `sysctl` (`KERN_PROC_PATHNAME`) |
| `pkg add` of the package, `termira --version`, `man termira.toml`, terminfo, `pkg delete` (no file left) | OK |
| GPU renderer on real hardware (Vulkan through Mesa or the NVIDIA driver) | not tried |
| X11 session, keyboard shortcuts typed by a person, clipboard with another application | not tried |

## How it differs from Linux

| Area | FreeBSD |
|---|---|
| PTY | `openpty` from libutil (BSD prototype with mutable pointers, as on macOS); no `IUTF8` flag (FreeBSD's line discipline has none) |
| Process name, command line, working directory | no `/proc` by default: `sysctl` `KERN_PROC_PATHNAME`, `KERN_PROC_ARGS` and `KERN_PROC_CWD` (`crates/termira-term/src/pty/pty_unix.rs`) |
| Child processes of a mux pane | `sysctl` `KERN_PROC_PROC`, reading `ki_pid` / `ki_ppid` at their offsets and stepping by `ki_structsize` (`crates/termira-mux/src/procs.rs`) |
| Peer user of the mux socket | `getpeereid` (as on macOS) |
| Accessibility bus user id | read from a file the process creates (no `/proc/self`) |
| Serial ports, custom speeds | the speed is a plain number: `cfsetspeed` with the rate itself |
| `O_NOFOLLOW` (file transfers) | `0x100`, as on macOS and the other BSDs (`crates/termira-xfer/src/session.rs`) |

### Found on FreeBSD

- File transfers opened received files with Linux x86's `O_NOFOLLOW` value (`0o400000`) on every system. On FreeBSD that value is
  `O_DIRECTORY` (opens failed); on macOS and on Linux ARM it is not `O_NOFOLLOW` at all, so a symbolic link placed at the target path
  was followed. Fixed in 1.6.5 with the right value per system and a test that a link is refused.

## Building

- **On FreeBSD**: `packaging/freebsd/build.sh` (from the repository root) builds the binary and writes
  `dist/termira-<version>-x86_64-freebsd.pkg` with `pkg create`. Build paths are replaced by neutral ones in the binary.
- **From Linux** (compile only): `packaging/freebsd/cross.sh <cargo arguments>` downloads the FreeBSD 14.5 base system once (digest
  checked), then runs cargo for `x86_64-unknown-freebsd` with clang and lld. The CI uses it (`ci.yml`, job `freebsd`) for clippy,
  the compilation of the tests and a release build. The tests themselves and the package need FreeBSD.

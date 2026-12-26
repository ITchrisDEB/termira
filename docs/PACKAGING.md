# Packaging

## AppImage

`packaging/appimage/build.sh` builds `termira-<version>-<arch>.AppImage` (x86_64 and aarch64 are known to the script).

```sh
packaging/appimage/build.sh          # builds in a Debian 12 container with podman, writes ./dist/termira-<version>-<arch>.AppImage
packaging/appimage/build.sh --inner  # same, in the current environment (this is what the container and the CI run)
```

What it does: `cargo build --release --locked -p termira` (toolchain 1.100.0, as in the CI), then assembles an AppDir:
the binary, `termira.desktop`, the icons of `data/icons` (hicolor sizes and scalable, icon name `termira`), the manual
pages of `man/`, and the **terminfo entry `termira`** (compiled with `tic` through `termira terminfo install` into a scratch
directory). `AppRun` appends the bundled terminfo directory to `TERMINFO_DIRS`, so `TERM=termira` works on hosts that do not
have the entry. There is no AppStream metainfo file in the repository yet, so the AppImage has none (`--no-appstream`).
There is no `termira-mcp` binary in this workspace.

`appimagetool` 1.9.0 and the type-2 runtime (tag 20251108) are downloaded into `~/.cache/termira-appimage` and checked against
SHA-256 digests pinned in the script. The tool is always started with `--appimage-extract-and-run`, so the build needs no FUSE.
The podman volumes `termira-appimage-target` (build output) and `termira-appimage-cargo` (cargo and rustup) are reused between
builds; nothing is written to the source tree.

### Portability

The binary links only `libc`, `libm` and `libgcc_s`. The windowing, clipboard and font libraries are not bundled.
Building in Debian 12 sets the baseline: **glibc 2.36 or newer** (the script prints the highest `GLIBC_` symbol it found).
Hosts older than that (for example Ubuntu 20.04, RHEL 8) are not supported.

- A monospace font is **not bundled**: the host needs one (`fc-match monospace` must find something, for example DejaVu Sans Mono).
- To run the AppImage itself the host needs FUSE 2 (`libfuse2`). Without it: `./termira-*.AppImage --appimage-extract-and-run`
  (or `--appimage-extract` and run `squashfs-root/AppRun`). This is also what containers need.
- The mux daemon and `termira msg` re-launch the binary from inside the AppImage; they only work while the AppImage is running
  (the mount disappears with it). Install the AppImage in a stable place (`~/Applications`) if you rely on them.
- AppImage launchers rewrite the `Exec=` lines of the `.desktop` file (including the `NewTab` and `Quake` actions).

## Arch Linux

`packaging/arch/PKGBUILD` (release, source = GitHub tag archive `v<ver>`, checksum `SKIP`) and `packaging/arch/git/PKGBUILD` (`termira-git`,
latest commit). Arch ships `rust` >= 1.100 (1.100.1 when checked), so the distribution toolchain is used, not rustup.
`cargo build --release --frozen -p termira` after `cargo fetch --locked`; installs the binary, `.desktop`, hicolor icons,
man pages, bash/zsh/fish completions, the compiled terminfo `termira` (`tic` on `crates/termira-shell/scripts/termira.ti`) and the licences.

```sh
packaging/arch/build.sh   # archlinux container (podman), user `builder`, makepkg; writes dist/termira-<ver>-1-x86_64.pkg.tar.zst
```

The script builds from a tarball of the working tree (same layout as the GitHub archive), with the podman volumes `termira-arch-target`
and `termira-arch-cargo`, and runs `namcap`. The AUR is not published.

## Debian / Ubuntu (`.deb`)

`packaging/deb/build.sh` builds `termira_<ver>-1_<arch>.deb` in a `debian:12` container (podman volumes `termira-deb-target`, `termira-deb-cargo`),
with `dpkg-deb` and a staged tree. `cargo-deb` was not used: terminfo has to be compiled with `tic` and ~100 man pages gzipped, which it cannot do
without adding metadata to a crate `Cargo.toml`; `dpkg-deb` is the standard tool and the file list is short. Content: binary, `.desktop`, hicolor icons, man pages (gzipped),
bash/zsh/fish completions, compiled terminfo `termira`, licences, `changelog.Debian.gz`. `Depends: libc6 (>= 2.35), libgcc-s1`;
`Recommends`: a monospace font, libxkbcommon, wayland-client, x11, fontconfig. The script runs `lintian` (informational).

## Fedora / RHEL family (`.rpm`)

`packaging/rpm/termira.spec` + `packaging/rpm/build.sh`: `rpmbuild -bb` in a `fedora:43` container (override with `BUILD_IMAGE`) from a tarball of the
working tree; same files as the deb (`/usr/share/zsh/site-functions`, terminfo in `/usr/share/terminfo`). Rust 1.100.0 comes from rustup (the
distribution one is older than the CI toolchain), so this is **not** a Fedora-policy package (network at build time, no vendoring). `rpmlint` is informational.

## Flatpak

`packaging/flatpak/org.termira.Termira.yml` (app id `org.termira.Termira`; the desktop file and icons are renamed at install time because the repository
ships `termira.desktop`). Freedesktop 24.08 runtime + `rust-stable` extension, offline cargo build from `cargo-sources.json`, generated with
`flatpak-cargo-generator.py` (flatpak-builder-tools, MIT). **Prepared, not built** (no flatpak-builder here). Known limit: a terminal in a sandbox runs the
sandbox's shell; the manifest grants `--talk-name=org.freedesktop.Flatpak` so the shell can be `flatpak-spawn --host <shell>`. Not done: AppStream metainfo (required by Flathub), Flathub submission.

## FreeBSD (`.pkg`)

`packaging/freebsd/build.sh`, run on FreeBSD 14 from the repository root, builds `dist/termira-<ver>-x86_64-freebsd.pkg` with
`pkg create` from a staged tree under `/usr/local`: binary (build paths remapped), `.desktop`, hicolor icons, man pages (gzipped),
bash/zsh/fish/elvish completions, compiled terminfo `termira` and its source, licences. Dependencies: `vulkan-loader`, `libxkbcommon`,
`wayland`, `fontconfig` (the versions of the build host). The binary itself links only base-system libraries.
`packaging/freebsd/cross.sh <cargo args>` compiles for FreeBSD from Linux (CI job `freebsd`); it cannot run the tests or build the
package. Details and what was checked: [`FREEBSD.md`](FREEBSD.md).

## Homebrew

`packaging/homebrew/termira.rb` (Linux and macOS, `cargo install` through `std_cargo_args`, man pages, completions, terminfo; Linux also gets the desktop file and icons).
**Prepared, not run**: no brew here, and the formula was not tried on a Mac (the port itself was built and run on a Mac, see `docs/MACOS.md`). `sha256` is a placeholder until the tag archive exists. Goes into a tap repository.

## macOS

`packaging/macos/build.sh` (on a Mac; `universal` by default, `native` for this architecture only; `FEATURES=gpu` for the Metal renderer):
`target/release/macos/Termira.app` (binary merged by `lipo`, ad-hoc `codesign`) and `Termira-<version>.dmg` laid out by
`create-dmg` (background, app + `Applications` link; refused if its `.DS_Store` records a personal path). Not notarized. Built and opened on an Apple M3 Pro (macOS 27, 2026-12-02)
(Apple's licence allows macOS only on Apple hardware, so the `.dmg` is built on a Mac).

### One package at a time

Packages (AppImage, Arch, `.deb`, `.rpm`, archive) are built **one after the other, never in parallel**: the build scripts share
Cargo caches and podman volumes. Run them sequentially.

### Status

Verified (podman, x86_64): every Linux package is built, installed in a fresh container and started. Not done: aarch64 build, AppStream metainfo,
signing, update information (zsync).

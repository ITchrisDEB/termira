#!/bin/sh
# Builds termira_<version>-1_<arch>.deb with dpkg-deb (no cargo-deb: the file list is short and fixed, and one tool less to pin).
#
#   packaging/deb/build.sh            build in a Debian 12 container (podman), output in ./dist
#   packaging/deb/build.sh --inner    do the work in the current environment (used inside the container and by the CI)
#
# Environment: OUT_DIR (default <repo>/dist), BUILD_IMAGE (default docker.io/library/debian:12), CARGO_TARGET_DIR (inner mode only).
# Debian 12 sets the build baseline (glibc 2.36; the binary needs symbols up to 2.35), like the AppImage. See docs/PACKAGING.md.
set -eu

RUST_TOOLCHAIN=1.100.0   # toolchain pinned for the project
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)
OUT_DIR=${OUT_DIR:-$ROOT/dist}

if [ "${1:-}" != "--inner" ]; then
  command -v podman >/dev/null || { echo "podman is required (or run with --inner inside a Debian 12 environment)" >&2; exit 1; }
  mkdir -p "$OUT_DIR"
  exec podman run --rm \
    -v "$ROOT:/src:ro,Z" -v "$OUT_DIR:/out:Z" \
    -v termira-deb-target:/target -v termira-deb-cargo:/cargo \
    -e CARGO_HOME=/cargo/home -e RUSTUP_HOME=/cargo/rustup -e CARGO_TARGET_DIR=/target \
    -e OUT_DIR=/out -w /src \
    "${BUILD_IMAGE:-docker.io/library/debian:12}" sh /src/packaging/deb/build.sh --inner
fi

# ---- inner part -------------------------------------------------------------------------------------------------
cd "$ROOT"
mkdir -p "$OUT_DIR"
if ! command -v cc >/dev/null || ! command -v curl >/dev/null || ! command -v tic >/dev/null || ! command -v dpkg-deb >/dev/null; then
  for i in 1 2 3; do
    rm -rf /var/lib/apt/lists/* /var/cache/apt/*.bin
    apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      build-essential pkg-config curl ca-certificates ncurses-bin file lintian >/dev/null && break
    echo "apt: attempt $i failed"; sleep 5
  done
fi
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v cargo >/dev/null; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$RUST_TOOLCHAIN" >/dev/null
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/termira-pkg-target}

# Build paths (home, cargo registry, sources) are replaced by neutral ones in the binary (no local path is shipped).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/termira"
cargo build --release --locked -p termira
BIN="$CARGO_TARGET_DIR/release/termira"

ARCH=$(dpkg --print-architecture)
STAGE="$CARGO_TARGET_DIR/deb/termira"
rm -rf "$STAGE"
install -Dm755 "$BIN" "$STAGE/usr/bin/termira"
strip "$STAGE/usr/bin/termira" 2>/dev/null || true

install -Dm644 data/termira.desktop "$STAGE/usr/share/applications/termira.desktop"
for f in data/icons/termira-*.png; do
  n=${f##*/termira-}; n=${n%.png}
  install -Dm644 "$f" "$STAGE/usr/share/icons/hicolor/${n}x${n}/apps/termira.png"
done
install -Dm644 data/icons/termira.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/termira.svg"

for f in man/*.1; do install -Dm644 "$f" "$STAGE/usr/share/man/man1/${f##*/}"; done
for f in man/*.5; do [ -e "$f" ] && install -Dm644 "$f" "$STAGE/usr/share/man/man5/${f##*/}"; done
gzip -9n "$STAGE"/usr/share/man/man*/*

install -Dm644 completions/termira.bash "$STAGE/usr/share/bash-completion/completions/termira"
install -Dm644 completions/termira.zsh "$STAGE/usr/share/zsh/vendor-completions/_termira"
install -Dm644 completions/termira.fish "$STAGE/usr/share/fish/vendor_completions.d/termira.fish"

# terminfo entry `termira`, compiled from the source shipped in the repository.
install -d "$STAGE/usr/share/terminfo"
tic -x -o "$STAGE/usr/share/terminfo" crates/termira-shell/scripts/termira.ti

install -d "$STAGE/usr/share/doc/termira"
install -m644 NOTICE THIRD_PARTY_LICENSES "$STAGE/usr/share/doc/termira/"
install -m644 LICENSE "$STAGE/usr/share/doc/termira/copyright"
{ echo "termira ($VERSION-1) unstable; urgency=low"; echo; echo "  * Package built from the source tree (see docs/RELEASE_NOTES.md)."; echo
  echo " -- termira contributors <noreply@example.invalid>  $(date -u -R)"; } | gzip -9n > "$STAGE/usr/share/doc/termira/changelog.Debian.gz"

SIZE=$(du -sk "$STAGE" | cut -f1)
install -d "$STAGE/DEBIAN"
# Depends: the binary links only libc, libm and libgcc_s (checked with ldd in the build log). The windowing, keyboard and
# clipboard libraries are loaded at run time if present; they are Recommends. A monospace font is a Recommends too. So are
# Vulkan and EGL with the Mesa drivers, loaded by the GPU renderer (the CPU renderer takes over without them).
cat > "$STAGE/DEBIAN/control" <<CTL
Package: termira
Version: $VERSION-1
Section: x11
Priority: optional
Architecture: $ARCH
Installed-Size: $SIZE
Maintainer: termira contributors <noreply@example.invalid>
Homepage: https://github.com/ITchrisDEB/termira
Depends: libc6 (>= 2.35), libgcc-s1
Recommends: fonts-dejavu-core | fonts-noto-mono, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libxcb1, fontconfig, libvulkan1, libegl1, mesa-vulkan-drivers
Description: Tiling terminal emulator written in Rust
 termira is a GPU-accelerated terminal emulator with tabs, splits, a multiplexer
 daemon, shell integration and a command-line control interface.
CTL
find "$STAGE" -type d -exec chmod 755 {} +

OUT="$OUT_DIR/termira_${VERSION}-1_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "== ldd"; ldd "$BIN" || true
echo "== highest GLIBC symbol"; objdump -T "$BIN" 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n1 || true
echo "== lintian (informational)"; lintian --no-tag-display-limit "$OUT" || true
echo "built $OUT"

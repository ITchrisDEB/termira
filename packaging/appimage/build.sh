#!/bin/sh
# Builds termira-<version>-<arch>.AppImage.
#
#   packaging/appimage/build.sh            build in a Debian 12 container (podman), output in ./dist
#   packaging/appimage/build.sh --inner    do the work in the current environment (used inside the container and by the CI)
#
# Environment: OUT_DIR (default <repo>/dist), CACHE_DIR (appimagetool downloads, default ~/.cache/termira-appimage),
# BUILD_IMAGE (default docker.io/library/debian:12), CARGO_TARGET_DIR (inner mode only; the container mode uses a podman volume).
# Why Debian 12: the AppImage needs at least the glibc of the machine that built it (Debian 12 = glibc 2.36). See docs/PACKAGING.md.
set -eu

TOOL_VERSION=1.9.0
RUNTIME_TAG=20251108
RUST_TOOLCHAIN=1.100.0   # toolchain pinned for the project
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
ARCH=${ARCH:-$(uname -m)}
case "$ARCH" in
  x86_64)
    TOOL_SHA=46fdd785094c7f6e545b61afcfb0f3d98d8eab243f644b4b17698c01d06083d1
    RUNTIME_SHA=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
  aarch64)
    TOOL_SHA=04f45ea45b5aa07bb2b071aed9dbf7a5185d3953b11b47358c1311f11ea94a96
    RUNTIME_SHA=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
  *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)
OUT_DIR=${OUT_DIR:-$ROOT/dist}
CACHE_DIR=${CACHE_DIR:-$HOME/.cache/termira-appimage}

if [ "${1:-}" != "--inner" ]; then
  command -v podman >/dev/null || { echo "podman is required (or run with --inner inside a Debian 12 environment)" >&2; exit 1; }
  mkdir -p "$OUT_DIR" "$CACHE_DIR"
  # Source read-only; target and cargo/rustup homes in named volumes (nothing in /tmp, nothing in the source tree).
  exec podman run --rm \
    -v "$ROOT:/src:ro,Z" -v "$OUT_DIR:/out:Z" -v "$CACHE_DIR:/cache:Z" \
    -v termira-appimage-target:/target -v termira-appimage-cargo:/cargo \
    -e CARGO_HOME=/cargo/home -e RUSTUP_HOME=/cargo/rustup -e CARGO_TARGET_DIR=/target \
    -e OUT_DIR=/out -e CACHE_DIR=/cache -e ARCH="$ARCH" -w /src \
    "${BUILD_IMAGE:-docker.io/library/debian:12}" sh /src/packaging/appimage/build.sh --inner
fi

# ---- inner part -------------------------------------------------------------------------------------------------
cd "$ROOT"
mkdir -p "$OUT_DIR" "$CACHE_DIR"
if ! command -v cc >/dev/null || ! command -v curl >/dev/null || ! command -v tic >/dev/null || ! command -v desktop-file-validate >/dev/null; then
  for i in 1 2 3; do
    rm -rf /var/lib/apt/lists/* /var/cache/apt/*.bin
    apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
      build-essential pkg-config curl ca-certificates ncurses-bin file desktop-file-utils >/dev/null && break
    echo "apt: attempt $i failed"; sleep 5
  done
fi
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v cargo >/dev/null; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$RUST_TOOLCHAIN" >/dev/null
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/termira-appimage-target}

fetch() { # url sha256 file
  if [ ! -f "$3" ] || ! echo "$2  $3" | sha256sum -c - >/dev/null 2>&1; then
    curl -sSfL --retry 3 -o "$3.part" "$1" && mv "$3.part" "$3"
    echo "$2  $3" | sha256sum -c - >/dev/null || { echo "checksum mismatch: $3" >&2; rm -f "$3"; exit 1; }
  fi
}
TOOL="$CACHE_DIR/appimagetool-$TOOL_VERSION-$ARCH"
RUNTIME="$CACHE_DIR/runtime-$RUNTIME_TAG-$ARCH"
fetch "https://github.com/AppImage/appimagetool/releases/download/$TOOL_VERSION/appimagetool-$ARCH.AppImage" "$TOOL_SHA" "$TOOL"
fetch "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_TAG/runtime-$ARCH" "$RUNTIME_SHA" "$RUNTIME"
chmod +x "$TOOL"

# Build paths (home, cargo registry, sources) are replaced by neutral ones in the binary (no local path is shipped).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/termira"
cargo build --release --locked -p termira
BIN="$CARGO_TARGET_DIR/release/termira"

APPDIR="$CARGO_TARGET_DIR/appimage/termira.AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/terminfo"
install -m755 "$BIN" "$APPDIR/usr/bin/termira"
strip "$APPDIR/usr/bin/termira" 2>/dev/null || true

# Desktop file and icons (icon name: termira).
install -m644 data/termira.desktop "$APPDIR/usr/share/applications/termira.desktop"
cp data/termira.desktop "$APPDIR/termira.desktop"
for f in data/icons/termira-*.png; do
  n=${f##*/termira-}; n=${n%.png}
  d="$APPDIR/usr/share/icons/hicolor/${n}x${n}/apps"; mkdir -p "$d"; install -m644 "$f" "$d/termira.png"
done
mkdir -p "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m644 data/icons/termira.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/termira.svg"
cp data/icons/termira-256.png "$APPDIR/termira.png"
ln -s termira.png "$APPDIR/.DirIcon"

# Manual pages (from the repository; CI checks they are up to date).
mkdir -p "$APPDIR/usr/share/man/man1" "$APPDIR/usr/share/man/man5"
cp man/*.1 "$APPDIR/usr/share/man/man1/"; cp man/*.5 "$APPDIR/usr/share/man/man5/"

# terminfo `termira`: compiled by the binary's own `terminfo install` into a scratch HOME (needs `tic`), then shipped.
SCRATCH=$(mktemp -d "$CARGO_TARGET_DIR/appimage-home.XXXXXX")
HOME="$SCRATCH" TERMINFO= TERMINFO_DIRS= "$BIN" terminfo install >/dev/null
cp -r "$SCRATCH/.terminfo/." "$APPDIR/usr/share/terminfo/"
rm -rf "$SCRATCH"
[ -n "$(find "$APPDIR/usr/share/terminfo" -type f -name termira)" ] || { echo "terminfo termira was not produced" >&2; exit 1; }

cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
export PATH="$HERE/usr/bin:$PATH"
# The bundled terminfo is a fallback after the system ones, so TERM=termira works on a host without it.
export TERMINFO_DIRS="${TERMINFO_DIRS:+$TERMINFO_DIRS:}$HERE/usr/share/terminfo:/etc/terminfo:/lib/terminfo:/usr/share/terminfo"
export MANPATH="$HERE/usr/share/man:${MANPATH:-}"
exec "$HERE/usr/bin/termira" "$@"
RUN
chmod +x "$APPDIR/AppRun"

# Portability report: highest glibc symbol version needed, and the shared libraries.
MAXGLIBC=$(objdump -T "$APPDIR/usr/bin/termira" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n1)
echo "needs: $MAXGLIBC"; ldd "$APPDIR/usr/bin/termira" || true

OUT="$OUT_DIR/termira-$VERSION-$ARCH.AppImage"
ARCH="$ARCH" "$TOOL" --appimage-extract-and-run --runtime-file "$RUNTIME" --no-appstream "$APPDIR" "$OUT"
chmod +x "$OUT"
echo "built: $OUT (needs $MAXGLIBC)"

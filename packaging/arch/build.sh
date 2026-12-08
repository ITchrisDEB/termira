#!/bin/sh
# Builds dist/termira-<version>-1-<arch>.pkg.tar.zst in an Arch Linux container (podman), as the non-root user `builder`.
#
#   packaging/arch/build.sh            build the package from the working tree (tarball of the sources, same layout as the GitHub tag archive)
#   packaging/arch/build.sh --inner    do the work inside an Arch container (used by the container mode and by the CI)
#
# Environment: OUT_DIR (default <repo>/dist), BUILD_IMAGE (default docker.io/library/archlinux:latest),
# CARGO_TARGET_DIR (inner mode; the container mode uses a podman volume), NAMCAP=1 to run namcap (default: yes).
# Rust: Arch ships the `rust` package >= 1.100 (the toolchain pinned in the CI), so no rustup is used.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)
OUT_DIR=${OUT_DIR:-$ROOT/dist}

if [ "${1:-}" != "--inner" ]; then
  command -v podman >/dev/null || { echo "podman is required (or run with --inner in an Arch container)" >&2; exit 1; }
  mkdir -p "$OUT_DIR"
  exec podman run --rm \
    -v "$ROOT:/src:ro,Z" -v "$OUT_DIR:/out:Z" \
    -v termira-arch-target:/target -v termira-arch-cargo:/cargo \
    -e OUT_DIR=/out -e CARGO_TARGET_DIR=/target -e CARGO_HOME=/cargo -e NAMCAP="${NAMCAP:-1}" -w /src \
    "${BUILD_IMAGE:-docker.io/library/archlinux:latest}" sh /src/packaging/arch/build.sh --inner
fi

# ---- inner part (root in the container, then `builder`) ----------------------------------------------------------
SRC=${SRC:-$ROOT}
pacman -Syu --noconfirm --needed base-devel rust git ncurses namcap hicolor-icon-theme vulkan-icd-loader libglvnd libxkbcommon libxkbcommon-x11 >/dev/null
id builder >/dev/null 2>&1 || useradd -m builder
mkdir -p "$CARGO_TARGET_DIR" "$CARGO_HOME"; chown -R builder "$CARGO_TARGET_DIR" "$CARGO_HOME"
# builder owns /target and /cargo (volumes); /src is read-only, so the sources go through a tarball like the GitHub archive.
W=/home/builder/pkg; rm -rf "$W"; mkdir -p "$W/in"
tar -C "$SRC" --transform "s,^\\.,termira-$VERSION," \
  --exclude=./target --exclude=./dist --exclude=./.git --exclude=./fuzz/target -czf "$W/termira-$VERSION.tar.gz" .
cp "$SRC/packaging/arch/PKGBUILD" "$W/PKGBUILD"
chown -R builder "$W"
# The tarball is local: no download, no checksum (the PKGBUILD pins none anyway).
su builder -c "cd $W && CARGO_TARGET_DIR=$CARGO_TARGET_DIR CARGO_HOME=$CARGO_HOME makepkg --noconfirm --skipchecksums -f"
su builder -c "cd $W && makepkg --printsrcinfo > .SRCINFO"
PKG=$(ls "$W"/termira-"$VERSION"-1-*.pkg.tar.zst)
if [ "${NAMCAP:-1}" = 1 ]; then
  echo "== namcap PKGBUILD"; namcap "$W/PKGBUILD" || true
  echo "== namcap package"; namcap "$PKG" || true
fi
mkdir -p "$OUT_DIR"; cp "$PKG" "$OUT_DIR/"
echo "built: $OUT_DIR/$(basename "$PKG")"

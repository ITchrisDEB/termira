#!/bin/sh
# Builds termira-<version>-1.<dist>.<arch>.rpm with rpmbuild.
#
#   packaging/rpm/build.sh            build in a Fedora container (podman), output in ./dist
#   packaging/rpm/build.sh --inner    do the work in the current environment (used inside the container and by the CI)
#
# Environment: OUT_DIR (default <repo>/dist), BUILD_IMAGE (default registry.fedoraproject.org/fedora:43; an AlmaLinux 9
# image also works), CARGO_TARGET_DIR (inner mode only).
set -eu

RUST_TOOLCHAIN=1.100.0   # toolchain pinned for the project
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)
OUT_DIR=${OUT_DIR:-$ROOT/dist}

if [ "${1:-}" != "--inner" ]; then
  command -v podman >/dev/null || { echo "podman is required (or run with --inner inside a Fedora environment)" >&2; exit 1; }
  mkdir -p "$OUT_DIR"
  exec podman run --rm \
    -v "$ROOT:/src:ro,Z" -v "$OUT_DIR:/out:Z" \
    -v termira-rpm-target:/target -v termira-rpm-cargo:/cargo \
    -e CARGO_HOME=/cargo/home -e RUSTUP_HOME=/cargo/rustup -e CARGO_TARGET_DIR=/target \
    -e OUT_DIR=/out -w /src \
    "${BUILD_IMAGE:-registry.fedoraproject.org/fedora:43}" sh /src/packaging/rpm/build.sh --inner
fi

# ---- inner part -------------------------------------------------------------------------------------------------
cd "$ROOT"
mkdir -p "$OUT_DIR"
for i in 1 2 3; do
  dnf -y -q install rpm-build gcc make curl tar gzip ncurses desktop-file-utils rpmlint >/dev/null 2>&1 && break
  echo "dnf: attempt $i failed"; sleep 5
done
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v cargo >/dev/null; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$RUST_TOOLCHAIN" >/dev/null
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/.cache/termira-pkg-target}

TOP=$CARGO_TARGET_DIR/rpmbuild
rm -rf "$TOP"; mkdir -p "$TOP/SOURCES" "$TOP/SPECS"
# Source tarball of the working tree (read-only mount), without build output.
tar --exclude=./target --exclude=./dist --exclude=./.git --exclude=./fuzz/target \
    --transform "s,^\./,termira-$VERSION/," -czf "$TOP/SOURCES/termira-$VERSION.tar.gz" .
rpmbuild -bb --define "_topdir $TOP" --define "pkgver $VERSION" packaging/rpm/termira.spec
cp "$TOP"/RPMS/*/termira-*.rpm "$OUT_DIR/"
echo "== rpmlint (informational)"; rpmlint "$TOP"/RPMS/*/termira-*.rpm || true
echo "built:"; ls "$TOP"/RPMS/*/

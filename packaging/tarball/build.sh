#!/bin/sh
# Assembles dist/termira-<version>-<arch>-linux.tar.gz from the source tree and an already built binary.
#   packaging/tarball/build.sh BINARY [OUT_DIR]
# The binary is built by the caller (release builds use Debian 12 for a broad glibc compatibility).
set -eu
BIN=${1:?usage: build.sh BINARY [OUT_DIR]}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT=${2:-$ROOT/dist}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
ARCH=$(uname -m)
NAME="termira-$VERSION-$ARCH-linux"
STAGE=$(mktemp -d)/$NAME
mkdir -p "$STAGE/bin" "$STAGE/share/man/man1" "$STAGE/share/man/man5" "$STAGE/share/terminfo" "$STAGE/share/completions" "$STAGE/share/applications"
install -m755 "$BIN" "$STAGE/bin/termira"
strip "$STAGE/bin/termira" 2>/dev/null || true
cp "$ROOT"/man/*.1 "$STAGE/share/man/man1/"
cp "$ROOT"/man/*.5 "$STAGE/share/man/man5/"
cp "$ROOT/crates/termira-shell/scripts/termira.ti" "$STAGE/share/terminfo/"
for s in bash zsh fish elv; do cp "$ROOT/completions/termira.$s" "$STAGE/share/completions/"; done
cp "$ROOT/data/termira.desktop" "$STAGE/share/applications/"
for f in "$ROOT"/data/icons/termira-*.png; do
  n=${f##*/termira-}; n=${n%.png}
  mkdir -p "$STAGE/share/icons/hicolor/${n}x${n}/apps"; cp "$f" "$STAGE/share/icons/hicolor/${n}x${n}/apps/termira.png"
done
mkdir -p "$STAGE/share/icons/hicolor/scalable/apps"; cp "$ROOT/data/icons/termira.svg" "$STAGE/share/icons/hicolor/scalable/apps/"
cp "$ROOT/LICENSE" "$ROOT/NOTICE" "$ROOT/THIRD_PARTY_LICENSES" "$ROOT/README.md" "$STAGE/"
cp "$ROOT/docs/RELEASE_NOTES.md" "$STAGE/"
cp "$ROOT/packaging/tarball/INSTALL.md" "$ROOT/packaging/tarball/install.sh" "$STAGE/"
chmod 755 "$STAGE/install.sh"
mkdir -p "$OUT"
tar -C "$(dirname "$STAGE")" --owner=0 --group=0 --sort=name -czf "$OUT/$NAME.tar.gz" "$NAME"
rm -rf "$(dirname "$STAGE")"
echo "$OUT/$NAME.tar.gz"

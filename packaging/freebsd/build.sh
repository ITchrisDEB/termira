#!/bin/sh
# Build a FreeBSD package (.pkg) of termira. Run on FreeBSD from the
# repository root: packaging/freebsd/build.sh
# Needs rust (rustup or the lang/rust package) and pkgconf.
set -eu

ROOT=$(pwd)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
OUT=${OUT:-$ROOT/dist}
WORK=$(mktemp -d)
STAGE=$WORK/stage
PREFIX=/usr/local
trap 'rm -rf "$WORK"' EXIT

# Build paths (home, cargo registry, sources) are replaced by neutral ones in the binary (no local path is shipped).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$ROOT=/termira"
cargo build --release --locked -p termira

d=$STAGE$PREFIX
install -d "$d/bin" "$d/share/applications" "$d/man/man1" "$d/man/man5" \
  "$d/share/bash-completion/completions" "$d/share/zsh/site-functions" \
  "$d/share/fish/vendor_completions.d" "$d/share/elvish/lib" \
  "$d/share/licenses/termira" "$d/share/termira" "$d/share/terminfo"
install -s -m 755 "$TARGET_DIR/release/termira" "$d/bin/termira"
install -m 644 data/termira.desktop "$d/share/applications/termira.desktop"
for f in data/icons/termira-*.png; do
  n=${f##*-}; n=${n%.png}
  install -d "$d/share/icons/hicolor/${n}x${n}/apps"
  install -m 644 "$f" "$d/share/icons/hicolor/${n}x${n}/apps/termira.png"
done
install -d "$d/share/icons/hicolor/scalable/apps"
install -m 644 data/icons/termira.svg "$d/share/icons/hicolor/scalable/apps/termira.svg"
for f in man/*.1; do gzip -9n < "$f" > "$d/man/man1/${f##*/}.gz"; done
for f in man/*.5; do [ -e "$f" ] && gzip -9n < "$f" > "$d/man/man5/${f##*/}.gz"; done
install -m 644 completions/termira.bash "$d/share/bash-completion/completions/termira"
install -m 644 completions/termira.zsh "$d/share/zsh/site-functions/_termira"
install -m 644 completions/termira.fish "$d/share/fish/vendor_completions.d/termira.fish"
install -m 644 completions/termira.elv "$d/share/elvish/lib/termira-completions.elv"
install -m 644 crates/termira-shell/scripts/termira.ti "$d/share/termira/termira.ti"
tic -x -o "$d/share/terminfo" crates/termira-shell/scripts/termira.ti
for f in LICENSE NOTICE THIRD_PARTY_LICENSES; do
  install -m 644 "$f" "$d/share/licenses/termira/$f"
done

ABI=$(pkg config abi)
# Runtime libraries termira loads (versions from the build host's packages).
deps() {
  echo "deps: {"
  for o in graphics/vulkan-loader x11/libxkbcommon graphics/wayland x11-fonts/fontconfig; do
    n=$(pkg query %n "$o") && v=$(pkg query %v "$o") || { echo "missing build-host package $o" >&2; exit 1; }
    echo "  $n: { origin: $o, version: \"$v\" },"
  done
  echo "}"
}
DEPS=$(deps)
cat > "$WORK/+MANIFEST" <<EOF
name: termira
version: "$VERSION"
origin: x11/termira
comment: "GPU-accelerated terminal emulator"
www: "https://github.com/ITchrisDEB/termira"
maintainer: "nobody@example.invalid"
prefix: $PREFIX
abi: "$ABI"
arch: "$ABI"
licenselogic: single
licenses: [MIT]
desc: <<EOD
termira is a GPU-accelerated terminal emulator written in Rust, with tabs,
split panes, a multiplexer, plugins and a customizable status bar.
EOD
$DEPS
EOF
(cd "$STAGE" && find . -type f | sed 's|^\.||' | sort) > "$WORK/plist"

mkdir -p "$OUT"
pkg create -M "$WORK/+MANIFEST" -p "$WORK/plist" -r "$STAGE" -o "$OUT"
mv "$OUT/termira-$VERSION.pkg" "$OUT/termira-$VERSION-x86_64-freebsd.pkg"
echo "$OUT/termira-$VERSION-x86_64-freebsd.pkg"

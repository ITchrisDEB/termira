#!/bin/sh
# Builds Termira.app and Termira.dmg on macOS. Adapted from Alacritty's Makefile (`app`, `dmg`, `app-universal` targets, Apache-2.0).
# Run on macOS 27 (Apple silicon), native and universal. Needs: rustup targets, Xcode command line tools (lipo, codesign, hdiutil, sips,
# iconutil). The disk image is a plain `hdiutil` image (app + Applications link) with no `.DS_Store`: no Finder layout, so no path of
# the build machine (user name) is recorded in it.
# Usage: packaging/macos/build.sh [universal|native]
#   universal (default): one Termira.app for Apple silicon (arm64) and Intel (x86_64); native: this Mac's architecture only.
#   FEATURES=gpu packaging/macos/build.sh: also build the GPU renderer (wgpu on Metal); `renderer = "auto"` then uses it.
set -eu
cd "$(dirname "$0")/../.."
MODE="${1:-universal}"
FEAT=""
[ -n "${FEATURES:-}" ] && FEAT="--features $FEATURES"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=target/release/macos
APP="$OUT/Termira.app"
export MACOSX_DEPLOYMENT_TARGET="11.0"
# Build paths (home, cargo registry, sources) are replaced by neutral ones in the binary (no local path is shipped).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/termira"

if [ "$MODE" = universal ]; then
    cargo build --release -p termira $FEAT --target x86_64-apple-darwin
    cargo build --release -p termira $FEAT --target aarch64-apple-darwin
    BIN="$OUT/termira-universal"
    mkdir -p "$OUT"
    # Written next to the bundle, not over target/release/termira (cargo would then take the merged binary for its own output).
    lipo target/x86_64-apple-darwin/release/termira target/aarch64-apple-darwin/release/termira -create -output "$BIN"
else
    cargo build --release -p termira $FEAT
    BIN=target/release/termira
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/completions" "$APP/Contents/Resources/man"
sed "s/@VERSION@/$VERSION/" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
cp -p "$BIN" "$APP/Contents/MacOS/termira"
cp -p completions/* "$APP/Contents/Resources/completions/"
for m in man/*; do gzip -c "$m" > "$APP/Contents/Resources/man/$(basename "$m").gz"; done

# Icon: iconset from data/icons (16..512 px), then iconutil (Apple tool).
SET="$OUT/termira.iconset"
rm -rf "$SET"; mkdir -p "$SET"
for s in 16 32 64 128 256 512; do
    [ -f "data/icons/termira-$s.png" ] || continue
    cp "data/icons/termira-$s.png" "$SET/icon_${s}x${s}.png"
done
# Retina variants: the 2x of a size is the next size up.
cp data/icons/termira-32.png "$SET/icon_16x16@2x.png"
cp data/icons/termira-64.png "$SET/icon_32x32@2x.png"
cp data/icons/termira-256.png "$SET/icon_128x128@2x.png"
cp data/icons/termira-512.png "$SET/icon_256x256@2x.png"
sips -z 1024 1024 data/icons/termira-512.png --out "$SET/icon_512x512@2x.png" >/dev/null
iconutil -c icns "$SET" -o "$APP/Contents/Resources/termira.icns"

# Ad-hoc signature (as Alacritty does): no Developer ID, Gatekeeper will ask the user to allow it.
codesign --remove-signature "$APP" 2>/dev/null || true
codesign --force --deep --sign - "$APP"

# Disk image. Staging folder: only the app (not the iconset, nor a previous .dmg).
DMG="$OUT/Termira-$VERSION.dmg"
STAGE="$OUT/dmg"
rm -rf "$STAGE" "$OUT/Applications" "$DMG"; mkdir -p "$STAGE"
cp -Rp "$APP" "$STAGE/"
# Plain image (Alacritty: hdiutil create ... -format UDZO). No .DS_Store (the Finder writes one if it opens the folder).
ln -sfn /Applications "$STAGE/Applications"
find "$STAGE" -name .DS_Store -delete
hdiutil create "$DMG" -volname "Termira" -fs HFS+ -srcfolder "$STAGE" -ov -format UDZO
echo "Created $APP and $DMG ($MODE${FEATURES:+, features: $FEATURES}, ad-hoc signature)"

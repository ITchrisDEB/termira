#!/bin/sh
# Builds Termira.app and Termira.dmg on macOS. Adapted from Alacritty's Makefile (`app`, `dmg`, `app-universal` targets, Apache-2.0).
# Run on macOS 27 (Apple silicon), native and universal. Needs: rustup targets, Xcode command line tools (lipo, codesign, hdiutil, sips,
# iconutil, tiffutil) and create-dmg (MIT, `brew install create-dmg`, called as an external tool) for the laid-out disk image (background,
# icon positions). The Finder layout (`.DS_Store`) records the path of the intermediate image: build from a folder whose path holds no user
# name (e.g. /Users/Shared/termira-build); the script refuses an image whose `.DS_Store` names a home folder.
# Usage: packaging/macos/build.sh [universal|native]
#   universal (default): one Termira.app for Apple silicon (arm64) and Intel (x86_64); native: this Mac's architecture only.
#   The GPU renderer (wgpu on Metal) is built by default; FEATURES=... adds other cargo features.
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
find "$STAGE" -name .DS_Store -delete
command -v create-dmg >/dev/null 2>&1 || { echo "create-dmg is needed for the laid-out .dmg (brew install create-dmg)" >&2; exit 1; }
# Laid-out window: background (1x + 2x in one TIFF for Retina), app on the left, Applications link on the right (same points as the arrow
# drawn in dmg-background.png, 660x420 window).
BG="$OUT/dmg-background.tiff"
tiffutil -cathidpicheck packaging/macos/dmg-background.png packaging/macos/dmg-background@2x.png -out "$BG" >/dev/null
create-dmg \
    --volname "Termira" \
    --volicon "$APP/Contents/Resources/termira.icns" \
    --background "$BG" \
    --window-pos 200 120 \
    --window-size 660 420 \
    --icon-size 112 \
    --text-size 13 \
    --icon "Termira.app" 165 232 \
    --hide-extension "Termira.app" \
    --app-drop-link 495 232 \
    --hdiutil-quiet \
    "$DMG" "$STAGE"
rm -f "$BG"
# The image must not name the build machine's user: look in its .DS_Store for a home folder.
MNT=$(mktemp -d)
hdiutil attach -nobrowse -readonly -mountpoint "$MNT" "$DMG" >/dev/null
# (NUL bytes removed so that UTF-16 text is read as well.)
LEAK=$(LC_ALL=C tr -d '\000' < "$MNT/.DS_Store" | LC_ALL=C grep -a -o -E "(/|:)Users(/|:)[^S][^/:]*|$(id -un)" | sort -u | tr '\n' ' ')
hdiutil detach "$MNT" >/dev/null; rmdir "$MNT"
if [ -n "$LEAK" ]; then
    rm -f "$DMG"
    echo "refused: the .dmg layout records a personal path ($LEAK); build from a folder like /Users/Shared/termira-build" >&2
    exit 1
fi
echo "Created $APP and $DMG ($MODE${FEATURES:+, features: $FEATURES}, ad-hoc signature)"

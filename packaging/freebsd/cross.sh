#!/bin/sh
# Cross-compile termira for FreeBSD from Linux: packaging/freebsd/cross.sh <cargo arguments>
# Example: packaging/freebsd/cross.sh clippy --workspace --all-targets -- -D warnings
# Needs clang, lld, xz and rustup. The FreeBSD base system (libc, headers) is downloaded once into
# ${FREEBSD_SYSROOT:-~/.cache/termira-freebsd/<release>} and checked against the digest published in the release MANIFEST.
# Only compilation is possible here: the tests run on FreeBSD itself (see docs/FREEBSD.md).
set -eu

RELEASE=14.5-RELEASE
BASE_SHA256=d16b68fe0e9e136ce67ab1084042c848bbffecd1eb295f206bd1c6785deb45a4
TARGET=x86_64-unknown-freebsd
SYSROOT=${FREEBSD_SYSROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/termira-freebsd/$RELEASE}

if [ ! -e "$SYSROOT/.complete" ]; then
  mkdir -p "$SYSROOT"
  tmp="$SYSROOT/base.txz.part"
  curl -sSfL --retry 3 -o "$tmp" "https://download.freebsd.org/releases/amd64/$RELEASE/base.txz"
  echo "$BASE_SHA256  $tmp" | sha256sum -c - >/dev/null || { echo "base.txz: checksum mismatch" >&2; rm -f "$tmp"; exit 1; }
  tar xJf "$tmp" -C "$SYSROOT" --wildcards './lib/*' './usr/lib/*' './usr/include/*'
  rm -f "$tmp"
  touch "$SYSROOT/.complete"
fi

rustup target add "$TARGET" >/dev/null 2>&1 || true
cc="$SYSROOT/cc.sh"
printf '#!/bin/sh\nexec clang --target=x86_64-unknown-freebsd14 --sysroot=%s -fuse-ld=lld "$@"\n' "$SYSROOT" > "$cc"
chmod +x "$cc"
export CC_x86_64_unknown_freebsd="$cc" CARGO_TARGET_X86_64_UNKNOWN_FREEBSD_LINKER="$cc"
export AR_x86_64_unknown_freebsd="${AR_x86_64_unknown_freebsd:-llvm-ar}"

sub=$1; shift
exec cargo "$sub" --target "$TARGET" "$@"

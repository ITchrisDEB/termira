#!/bin/sh
# termira installer for the binary archive (Linux x86_64).
#   ./install.sh                         install for the current user, in ~/.local (no root needed)
#   sudo ./install.sh --prefix /usr/local  install for every user
#   ./install.sh --uninstall [--prefix P]  remove exactly what was installed
# Files installed: bin/termira, man pages (1 and 5), terminfo (with `tic -x` when available), completions (bash, zsh, fish,
# elvish), the desktop entry and the icons. A list of them is kept in <prefix>/share/termira/installed-files for --uninstall.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
PREFIX="$HOME/.local"
MODE=install
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX=${2:?--prefix needs a directory}; shift 2 ;;
    --prefix=*) PREFIX=${1#--prefix=}; shift ;;
    --uninstall) MODE=uninstall; shift ;;
    -h|--help) sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "install.sh: unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
done
LIST="$PREFIX/share/termira/installed-files"

if [ "$MODE" = uninstall ]; then
  [ -f "$LIST" ] || { echo "install.sh: nothing to remove ($LIST not found)" >&2; exit 1; }
  while IFS= read -r f; do rm -f "$f"; done < "$LIST"
  rm -f "$LIST"; rmdir "$PREFIX/share/termira" 2>/dev/null || true
  echo "termira removed from $PREFIX"
  exit 0
fi

[ -x "$HERE/bin/termira" ] || { echo "install.sh: run it from the extracted archive (bin/termira not found)" >&2; exit 1; }
mkdir -p "$PREFIX/share/termira"
: > "$LIST"
put() { # source destination mode
  mkdir -p "$(dirname "$2")"
  cp "$1" "$2"; chmod "$3" "$2"
  echo "$2" >> "$LIST"
}
put "$HERE/bin/termira" "$PREFIX/bin/termira" 755
for f in "$HERE"/share/man/man1/*.1; do put "$f" "$PREFIX/share/man/man1/${f##*/}" 644; done
for f in "$HERE"/share/man/man5/*.5; do put "$f" "$PREFIX/share/man/man5/${f##*/}" 644; done
put "$HERE/share/completions/termira.bash" "$PREFIX/share/bash-completion/completions/termira" 644
put "$HERE/share/completions/termira.zsh" "$PREFIX/share/zsh/site-functions/_termira" 644
put "$HERE/share/completions/termira.fish" "$PREFIX/share/fish/vendor_completions.d/termira.fish" 644
put "$HERE/share/completions/termira.elv" "$PREFIX/share/elvish/lib/termira-completions.elv" 644
put "$HERE/share/applications/termira.desktop" "$PREFIX/share/applications/termira.desktop" 644
for f in "$HERE"/share/icons/hicolor/*/apps/*; do
  rel=${f#"$HERE"/share/}
  put "$f" "$PREFIX/share/$rel" 644
done

# terminfo: compiled into <prefix>/share/terminfo (system install) or ~/.terminfo (user install, read by ncurses by default).
if command -v tic >/dev/null 2>&1; then
  if [ "$PREFIX" = "$HOME/.local" ]; then TI="$HOME/.terminfo"; else TI="$PREFIX/share/terminfo"; fi
  mkdir -p "$TI"
  if tic -x -o "$TI" "$HERE/share/terminfo/termira.ti" 2>/dev/null; then
    for f in $(find "$TI" -name termira -type f 2>/dev/null); do echo "$f" >> "$LIST"; done
    echo "terminfo: installed in $TI"
  else
    echo "terminfo: tic failed, TERM=termira will fall back to xterm-256color" >&2
  fi
else
  echo "terminfo: tic not found (package ncurses); TERM=termira will fall back to xterm-256color"
fi

echo "termira installed in $PREFIX: $("$PREFIX/bin/termira" --version)"
case ":$PATH:" in
  *":$PREFIX/bin:"*) ;;
  *) echo "note: $PREFIX/bin is not in your PATH; add it, e.g.: export PATH=\"$PREFIX/bin:\$PATH\"" ;;
esac

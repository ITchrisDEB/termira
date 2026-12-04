# Installing termira from the binary archive (Linux x86_64)

The archive holds a ready-to-run binary (built on Debian 12, glibc 2.36 or newer needed), its man pages, the terminfo entry,
shell completions, the desktop entry and the icons.

## Quick install

    tar xzf termira-1.3.0-x86_64-linux.tar.gz
    cd termira-1.3.0-x86_64-linux
    ./install.sh                             # for you only, in ~/.local (no root needed)
    sudo ./install.sh --prefix /usr/local    # or for every user

Then run `termira`. If `~/.local/bin` is not in your `PATH`, the installer says so and shows the line to add.

## Remove

    ./install.sh --uninstall                         # user install
    sudo ./install.sh --uninstall --prefix /usr/local

Only the files the installer copied are removed (their list is kept in `<prefix>/share/termira/installed-files`).

## What goes where

| File | Destination |
|---|---|
| `bin/termira` | `<prefix>/bin/termira` |
| `share/man/man1/*.1`, `share/man/man5/termira.toml.5` | `<prefix>/share/man/man1`, `man5` (`man termira`, `man termira.toml`) |
| `share/terminfo/termira.ti` | compiled with `tic -x` into `~/.terminfo` (user) or `<prefix>/share/terminfo` |
| `share/completions/` | bash, zsh, fish and elvish completion directories under `<prefix>/share` |
| `share/applications/termira.desktop`, `share/icons/` | `<prefix>/share/applications`, `<prefix>/share/icons/hicolor` |

Without `tic` (package `ncurses`), termira still works: programs then see `TERM=xterm-256color`.

## Without the installer

Copy `bin/termira` anywhere in your `PATH`; everything else is optional.

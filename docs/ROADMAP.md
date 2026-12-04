# Roadmap

What the community asks for and where termira stands: [`COMMUNITY.md`](COMMUNITY.md).

## Still to do

1. **Input**: IME input to try for real; real key → pixel latency to measure (no hardware bench yet), throughput comparison with Alacritty.
2. **Rendering**: optional smooth scrolling; contextual Arabic shaping is out of scope.
3. **Protocols**: OSC 66 (text size), multiple cursors, kitty "unscrolling"; rich copy `text/html` (needs a hand-written
   Wayland/X11 client: `wl-copy`/`xclip` offer only one MIME type at a time); Kitty Unicode placeholders not tried through tmux.
4. **Daemon**: native SSH client (today the system `ssh` is launched); TLS for `termira-mux` as an application layer.
5. **Interface**: several windows in a single process (today `new-window` launches a process); editing layouts and key tables, and
   creating a theme, in the interface; git worktrees and the agent diff view.
6. **Agents**: "blocked" and "working" default patterns to confirm on real model turns; Codex, Gemini CLI and Aider patterns unchecked (taken from their source).
7. **Packages**: aarch64 builds, AppStream metainfo, Flatpak and Homebrew (prepared, not built), AUR publication.
8. **macOS**: notarization, font smoothing settings, session restore and command palette to try by hand (see [`MACOS.md`](MACOS.md)).
9. **Memory**: ~100 MB resident at idle, three quarters of it font data read whole into memory (see [`PERF.md`](PERF.md)):
   map font files instead, load fallback faces on demand.

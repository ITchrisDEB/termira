# Code taken from third-party projects

Each taken file carries at the top a `// [termira] File taken …` block (project, commit, license,
modifications). An automatic check (`cargo run -p xtask -- check-vendored`, run by CI) verifies that this list and the
headers agree. I am not a lawyer: any license doubt is recorded here rather than decided.

## Taken files

| File (crates/termira-term/src/) | Origin | Upstream commit | License | Modifications |
|---|---|---|---|---|
| term/mod.rs | alacritty_terminal 0.26.0 | 94e7c88 | Apache-2.0 | OSC 133 marks (with column and arrival timestamp `time_ms`, repositioned on reflow by `term/marks.rs`), OSC 7 directory, bitflags/log/base64/unicode-width replaced, modifyOtherKeys/X10 (9)/SGR-pixels (1016) modes, keyboard mode stack fixed (`CSI = u`, drop of the oldest); pointer shapes (OSC 22: `mouse_icon`), OSC 9/99/777 notifications (`osc_notify`); fixes ED 1, DCH, IL/DL, DECOM, DSR 6, DECST8C, DECALN, CUU/CUD/CNL/CPL/CHA (margins, DECOM) (docs/CONFORMANCE.md) |
| term/cell.rs | same | same | Apache-2.0 | bitflags replaced, serde removed |
| term/color.rs | same | same | Apache-2.0 | none |
| term/search.rs | same (term/search.rs) | same | Apache-2.0 | bracket/semantic/line searches only, regex-automata removed |
| grid/mod.rs | same | same | Apache-2.0 | `scrolled_total` counter, history compaction (`HOT_LINES`, `Packable`) |
| grid/row.rs, storage.rs, resize.rs, tests.rs | same | same | Apache-2.0 | serde removed; row.rs, storage.rs, resize.rs: compacted history lines (re-expansion on demand) |
| grid/pack.rs, grid/pack_tests.rs | **written for termira** (no upstream code) | n/a | MIT | compact encoding of history lines; no code copied |
| index.rs, selection.rs, vi_mode.rs | same | same | Apache-2.0 | serde removed |
| event.rs | same | same | Apache-2.0 | `Cwd` event |
| termira-vte: lib.rs, params.rs | vte 0.15.0 | 3b3da71 | Apache-2.0 OR MIT | module paths, internal memchr; mod.rs: APC state and `apc_*` hooks, OSC ceiling |
| termira-vte: ansi.rs | vte 0.15.0 (ansi.rs) | 3b3da71 | Apache-2.0 OR MIT | `shell_mark`, `set_cwd`, `cursor_icon` reduced, private modes 9 and 1016; `apc_*`, `dcs_*`, `osc_1337`, `osc_notify` hooks; `cursor_icon` module completed (OSC 22) |
| pty/pty_unix.rs | portable-pty 0.9.0 + alacritty_terminal::tty | f892172 / 94e7c88 | MIT / Apache-2.0 | rewritten on libc and std |

Choices for the third-party crates Alacritty uses: `vte` **copied**; `regex-automata`, `bitflags`, `log`, `base64`,
`memchr`, `parking_lot`, `polling`, `unicode-width`, `cursor-icon`, `serde`, `home` **replaced** by internal code;
`rustix-openpty` and `signal-hook` **not taken** (PTY directly on `libc`); `toml_edit` **replaced** by our TOML reader/writer
(milestone 3). None of these crates is in `Cargo.toml` for the terminal core; only `libc` is.

`rustls` (with the pure-Rust `rustls-rustcrypto` provider; `ring` only as a test peer) is a **plain dependency** of `termira-mux` and `termira-assistant`, not vendored: see `docs/DEPENDENCIES.md`.

`rhai` (plugin runtime, MIT OR Apache-2.0) is a **plain dependency**, not vendored: see `docs/DEPENDENCIES.md`.

## Agent prompt strings (no code copied)

`crates/termira-agent/src/defaults.rs` (Codex and Gemini CLI sections) uses short user-visible strings read from
openai/codex (`codex-rs/tui/src/bottom_pane/approval_overlay.rs`, `status_indicator_widget.rs`, `bottom_pane/footer.rs`; Apache-2.0)
and google-gemini/gemini-cli (`packages/cli/src/ui/components/ToolConfirmationMessage.tsx`, `LoadingIndicator.tsx`, `InputPrompt.tsx`; Apache-2.0),
main branches, 2026-12-01. Only interface strings (facts) are used; no source code is copied.

## Ghostty ports (MIT)

Ghostty is written in Zig: any port of Zig code will be a faithful rewrite in Rust, with the notice
"Copyright (c) 2023 Mitchell Hashimoto, Ghostty contributors (MIT)" in the derived files and a line here
(original file, exact commit).

Table 1 (keyboard/mouse, `crates/termira-term/src/`, license: `third_party/LICENSE-MIT-ghostty`, commit 19da8d4c75b0f37d3cf53c3718d4538049c3f214):

| File (crates/termira-term/src/) | Original file (Ghostty) | Upstream commit | License | Notes |
|---|---|---|---|---|
| input/legacy.rs | src/input/function_keys.zig, src/input/key_encode.zig (`legacy`) | 19da8d4c75b0f37d3cf53c3718d4538049c3f214 | MIT | PC key tables, numeric keypad, Ctrl/Alt; F26 to F35 with no legacy form |
| input/modifyother.rs | src/input/key_encode.zig (modifyOtherKeys) | same | MIT | levels 1 and 2 |
| input/mouse.rs | src/input/mouse_encode.zig | same | MIT | no pixel-to-cell conversion (done by the caller); X10, UTF-8, SGR, SGR-pixels formats; horizontal wheels added |
| input/kitty.rs | src/input/key_encode.zig (`kitty`), src/input/kitty.zig | same | MIT | code table cross-checked with the public specification; multimedia keys and F26 to F35 added from it; kitty (GPLv3) was not read |

The `modifyOtherKeys`, X10 (9) and SGR-pixels (1016) modes added to `term/mod.rs` and `vte/ansi.rs` (taken from Alacritty)
are described in the "Modifications" header of `term/mod.rs`.

Table 2 (shell integration):

| Repository file | Origin (Ghostty, commit 19da8d4c75b0f37d3cf53c3718d4538049c3f214) | License | Modifications |
|---|---|---|---|
| crates/termira-gfx/src/kitty_cmd.rs | src/terminal/kitty/graphics_command.zig (key/value table, command form) | MIT | rewritten in Rust, non-incremental parsing, i64 values |
| crates/termira-gfx/src/kitty_load.rs | src/terminal/kitty/graphics_image.zig (loading) and graphics_exec.zig (error messages) | MIT | rewritten in Rust; only the parts read (see below) guided the code |
| crates/termira-gfx/src/kitty.rs | src/terminal/kitty/graphics_exec.zig (execute, query, transmit, display) | MIT | rewritten in Rust, without the Zig terminal (`GraphicsSink` trait), absolute lines |
| crates/termira-gfx/src/kitty_anim.rs | src/terminal/kitty/graphics_exec.zig (animation messages) | MIT | composition and timer rewritten from the Kitty documentation |
| crates/termira-gfx/src/kitty_delete.rs | src/terminal/kitty/graphics_exec.zig (`delete` function) and Kitty documentation | MIT | semantics of `d=` actions from the documentation; own code |
| crates/termira-shell/scripts/fish.fish | src/shell-integration/fish/vendor_conf.d/ghostty-shell-integration.fish | MIT | termira names/variables, cursor/sudo/ssh/PATH removed, OSC 133 marks omitted if fish already emits them, OSC 7 conditional |
| crates/termira-shell/src/inject/ (mechanisms: XDG_DATA_DIRS + vendor_conf.d for fish, vendor/autoload for nushell, elvish library via XDG_DATA_DIRS, temporary ZDOTDIR for zsh) | idea from src/termio/shell_integration.zig | MIT | rewritten in Rust, different code |

Actual reading for termira-gfx: the head of `graphics_command.zig` (`KV` structure, start of the parser), `graphics_exec.zig`
lines 1 to 460 (`execute`, `query`, `transmit`, `display`) and the list of error messages in the same file. The rest of
Ghostty (`graphics_storage.zig`, `graphics_image.zig`, `graphics_unicode.zig`, `graphics_animation.zig`) was **not**
read: storage, quotas, placements and animations in termira-gfx are written from the protocol documentation
(kitty repository's `docs/graphics-protocol.rst`, read as documentation only).

Deliberately not ported: `bash/ghostty.bash`, `bash/bash-preexec.sh`, `zsh/.zshenv`, `zsh/ghostty-integration` and
`elvish/lib/ghostty-integration.elv`. Their headers state that they derive from kitty's integration and are therefore
distributed under GPLv3 (the bash-preexec file carries the same notice). The bash, zsh, elvish, nushell and
xonsh scripts in `crates/termira-shell/scripts/` are **original**, written from the public OSC 133/OSC 7 specifications
alone and from the shell documentation; only the injection principle (ENV/--rcfile, ZDOTDIR, XDG_DATA_DIRS) is taken as an idea.

## No code copied (ideas only)

Terminator (GPL-2.0), kitty (GPLv3), rt (GPL), WezTerm, terminator-rust, iTerm2, Warp, Contour, foot.
Nothing under GPL must enter the repository.

GPU colour emoji and background image (`crates/termira/src/gpu.rs`, 2026-12-01): only the design idea of a separate RGBA atlas next to the
coverage atlas (glyphon, cosmic-text, wezterm and alacritty renderers, MIT/Apache-2.0) and of a plain textured quad for an image
(wgpu examples); no code copied, written for termira.

## Periodic reread of upstream (vendoring costs the fixes)

To do every quarter and on every security advisory, recording the date and the commit reread in this file:

1. Alacritty: compare `alacritty_terminal` since `94e7c88` (`git log 94e7c88..master -- alacritty_terminal`); bring over the
   crash, reflow and selection fixes.
2. vte: `git log 3b3da71..master`; bring over the parser fixes.
3. portable-pty (WezTerm's `pty/` directory): `git log f892172..main -- pty`.
4. Ghostty: read the GitHub security advisories (tmux mode had two) and the changelog of the parser,
   grapheme clusters and the Kitty protocol.
5. Rerun the fuzzing tests and `esctest` after each bring-over.

| Date | Project | Last commit reread | Notes |
|---|---|---|---|
| 2026-11-27 | alacritty_terminal | 94e7c88 | initial copy |
| 2026-11-27 | vte | 3b3da71 | initial copy |
| 2026-11-27 | portable-pty | f892172 | initial copy |

## Adapted from (macOS packaging, 2026-11-30)

- Alacritty (Apache-2.0): `extra/osx/Alacritty.app/Contents/Info.plist` and the `app`/`dmg`/`app-universal` targets of the `Makefile`
  became `packaging/macos/Info.plist` and `packaging/macos/build.sh` (ad-hoc `codesign`, `hdiutil create`, `lipo`). Run on macOS 27 (2026-12-02).
- create-dmg (MIT, https://github.com/create-dmg/create-dmg): called as an external tool, not copied, for the laid-out `.dmg`.

## Adapted from (macOS text, 2026-12-02)

- Alacritty's `crossfont` (Apache-2.0), `src/darwin/mod.rs`: the CoreText/CoreGraphics rasterisation of
  `crates/termira/src/font_coretext.rs` (fonts created from the resolved files, `CTFontGetBoundingRectsForGlyphs` for the bitmap box,
  `CTFontDrawGlyphs` into a bitmap context, colour fonts recognised by `kCTFontColorGlyphsTrait`), rewritten on the `objc2-core-text`
  and `objc2-core-graphics` bindings. The fallback through `CTFontCreateForString` with Apple's LastResort refused is the approach of
  kitty (GPL-3.0: the idea only, no code copied) and Ghostty (MIT).
- WezTerm (MIT) `ci/deploy.sh` and its `.app` layout were used as a second reference; no code copied.

## Searched before writing (sharing UI, TLS revocation, 2026-12-01)

- Prediction (Mosh-style local echo) and the roaming client already exist in `termira-mux` (`predict.rs`, `roam.rs`, fresh code from the published description; Mosh is GPL, nothing copied). The window only draws their output.
- Consent overlay, guests palette, link badges: they reuse the existing `Overlay::Confirm` / `Overlay::Palette` patterns of the application; no UI crate was added (the interface is the application's own renderer).
- TLS revocation: `rustls` (Apache-2.0/MIT/ISC) revokes through CRLs issued by a CA (`WebPkiClientVerifier::with_crls`), which does not fit self-signed certificates identified by fingerprint. The fingerprint list in `tls/revoked` is modelled on OpenSSH's `RevokedKeys` file (idea only, no code). Certificate generation stays the small DER writer already in `tls.rs` on top of `ring`; `rcgen` (MIT/Apache-2.0) was not added to keep the dependency tree unchanged. No code copied.

## Not vendored

`cosmic-text` 0.19 (MIT OR Apache-2.0) and its dependencies (`harfrust`, `skrifa`, `swash`, `fontdb`...) are used as ordinary crates behind the `cosmic` feature of `termira`; no file of them is copied here. See `docs/DEPENDENCIES.md` and `docs/FONTS.md`.

`skrifa` 0.44 (MIT OR Apache-2.0, Google Fontations) and `tiny-skia` 0.11 (BSD-3-Clause, port of Skia) are ordinary dependencies of `termira` for the COLRv1 renderer `font_colr.rs`; `naga` 30 (MIT OR Apache-2.0, gfx-rs) is an ordinary dependency behind the `gpu` feature for `shader.rs`. No file of them is copied. The `ColorPainter` follows the shape given in the skrifa documentation and the COLRv1 section of the OpenType specification; the damage tracking of `render/damage.rs` and the scissor of `gpu.rs` are written for termira (the idea of per-row damage exists in `alacritty_terminal`'s `TermDamage`, Apache-2.0, not copied: our fingerprints are over the rendered content, so the overlays and the selection are covered).

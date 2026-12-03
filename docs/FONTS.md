# Fonts: the `termira-font` crate

Pure Rust crate (std only, MIT license, no third-party code taken; `fontdue` is used only as a
dev-dependency to compare renderings). It is not yet wired into the application.

## Modules

| Module | Role |
|---|---|
| `reader`, `error` | bounded big-endian reading; typed `FontError` (`Truncated`, `BadMagic`, `MissingTable`, `Invalid`, `Unsupported`, `TooLarge`, `IndexOutOfRange`, `Io`) |
| `sfnt` | table directory, `.ttc/.otc` collections |
| `tables` | `head`, `maxp`, `hhea`, `hmtx`, `post`, `OS/2` |
| `cmap` | formats 4, 12 and 14 (variation selectors) |
| `glyf`, `outline` | `loca`/`glyf`, simple and composite glyphs (2x2, depth and component count bounded) |
| `raster` | quadratic/cubic flattening, exact 8-bit coverage by area (signed accumulator) |
| `font` | `Font`: cmap, line and cell metrics, outlines, `rasterize` |
| `gsub`, `gsub_apply`, `gsub_ctx` | GSUB types 1, 4, 5 (formats 1-3), 6 (formats 1-3), 7 |
| `shape`, `cellwidth` | `shape_line`, width in cells |
| `name`, `discover` | `name` table, directory walk, `fc-match` fallback |

## Use

```rust
use termira_font::{Font, Shaper};
let font = Font::from_file("/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf".as_ref(), 0)?;
let cell = font.cell_metrics(16.0);                 // integer width/height/baseline
for run in font.shape_line("a -> b != c") {         // calt + liga + clig
    let bmp = font.rasterize(run.glyph, 16.0)?;     // coverage 0..255
    // draw at x = run.col * cell.width ; the ligature covers run.cells cells
}
let sans = Shaper::with_features(&font, &[]);       // ligatures disabled
```

`GlyphRun { glyph, col, cells, text, substituted }`: `col`/`cells` give the place on the grid, `text`
the source byte range. A `liga` ligature (type 4) merges N glyphs into one with `cells = N`;
the `calt` ligatures of JetBrains Mono/Fira Code (type 6, 1:1 substitutions of contextual forms)
keep one glyph per cell, marked `substituted`. In both cases the sum of `cells` equals the
line width. Combining marks have `cells = 0` and the column of their base.

## Discovery

`discover::font_dirs()` (`/usr/share/fonts`, `/usr/local/share/fonts`, `XDG_DATA_DIRS`, `XDG_DATA_HOME`,
`~/.local/share/fonts`, `~/.fonts`), `scan_dirs` (partial read: header, `name`, `head`, `OS/2`,
`post`, without loading the whole file), `best_match` (family, then italic, then the closest weight),
`locate` (walk, then `fc-match` fallback if it is installed).

## Known limits

- CFF/CFF2 outlines (PostScript `.otf`): not handled, `Font::from_bytes` returns `Unsupported`.
- Variable fonts: only the default instance is rendered (no `gvar`/`fvar`).
- GSUB: types 2, 3, 8 absent; lookup flags (ignore marks...) not interpreted; features
  are taken for the `DFLT`/`latn` scripts (default language) with no language mechanism.
- No GPOS, no kerning, no mark anchoring; composites by point matching
  are placed with a zero offset; no hinting.
- `cellwidth` is a compact approximation of `wcwidth`, not the full Unicode table.
- Fill rule: non-zero approximated by `min(|sum|, 1)` (like fontdue); two opposite contours
  that overlap cancel out.

## Tests

`cargo test -p termira-font`: unit tests, comparison with fontdue (DejaVu Sans Mono, JetBrains Mono at
12/16/24 px: mean gap measured 0.25 to 0.55 out of 255, worst glyph 2.4), JetBrains Mono ligatures
(`->`, `=>`, `!=`, `==`, `>=`, `<=`, `::`, `&&`), robustness (truncations at ~150 lengths,
deterministic random byte corruptions), discovery. Tests that depend on a system font
are skipped if the file is absent. Fira Code is not installed on the development
machine: its ligatures are not tested.

## Text engine of the application (`appearance.text_engine`)

The application (`crates/termira/src/font.rs`) has two engines behind the same `FontSet`/`GlyphCache`, so the software renderer and the
GPU atlas (`gpu.rs`, which reads `GlyphCache`) both get the choice:

| | `fontdue` (default) | `cosmic` (`cargo build --features cosmic`) |
|---|---|---|
| Font choice | fontconfig / directory scan, fallback by `fc-match` subprocess | same files for the four styles, then `cosmic-text` fallback (`fontdb`, system fonts loaded once on the first missing character) |
| Rasteriser | `fontdue` (no hinting) | `swash` (hinting turned off, to keep the same cell grid), colour outlines (COLR) and colour bitmaps (CBDT, `sbix`) |
| Box drawing, blocks, powerline | built in (`builtin.rs`), unchanged | unchanged |
| Ligatures, `CBDT` emoji sequences | `termira-font` | `termira-font` (ligature glyphs are rasterised by id by `swash`) |

`text_engine = "cosmic"` in a build without the feature prints a warning and keeps `fontdue`. The value is read at start-up.

### macOS: CoreText (default engine there)

On macOS the default engine draws through the system (`crates/termira/src/font_coretext.rs`, compiled on macOS only; Linux is unchanged):

- the four style files are resolved as on Linux, but the scan of the Apple font folders runs **before** `fc-match` (a fontconfig from
  conda or Homebrew answers with any font); `monospace` means **SF Mono** (shipped inside Terminal.app), Menlo when it is missing;
- a missing character is resolved by `CTFontCreateForString` (CJK, Korean, symbols), once per character; Apple's **LastResort** font
  (a box for every code point) is never taken as a fallback, as in kitty and Ghostty;
- glyphs are drawn by `CTFontDrawGlyphs` into a CoreGraphics bitmap (grey mask, RGBA for colour fonts); emoji clusters (flags, skin
  tones, ZWJ families: Apple's `morx` ligatures) are laid out by `CTLine`;
- adapted from the `darwin` backend of Alacritty's `crossfont` (Apache-2.0, see `VENDORED.md`). The `cosmic` engine does not use CoreText.

Verified on an Apple M3 Pro (macOS 27): SF Mono in four styles, combining accents, `漢字 あ 한`, `⎈ ⌘ ▶ ∑`, 😀 🇫🇷 👍🏽 👨‍👩‍👧, in software
and Metal rendering, about 110–120 MB resident (up to 991 MB before, when the 190 MB emoji font was read whole).

### Shared by both systems (1.1.0)

- `termira-font` reads `sbix` colour bitmaps (Apple Color Emoji) besides `CBDT`.
- Fonts read by `termira-font` are mapped in memory (`mmap`, `Font::from_storage` with `FontBytes`) instead of being copied to the heap.
- A combining mark whose ink starts left of its cell (no GPOS anchors are read) is centred on its base.
`TERMIRA_TEXT_ENGINE=fontdue|cosmic` overrides it (tests, measures). `fontdue` is still needed by the default build, so nothing was removed.

Measured (DejaVu Sans Mono 16 px, release): cell width, height and ascent equal to within 1 px at 12/16/21/32 px;
mean coverage gap between the two rasterisers 0.30 out of 255 per pixel on 26 characters; full-screen software render 200x50:
warm 2.7 ms for both engines (the glyph cache sits above the engine), first draw 3.5 ms (cosmic) against 3.3 to 4.4 ms (fontdue); loading
the font 18 to 22 ms (cosmic) against 35 to 58 ms (fontdue); 1,700 glyphs rasterised cold 130 to 600 ms (cosmic, the spread is the one-off system font scan)
against 400 to 510 ms (fontdue, which starts an `fc-match` process for each missing character). Release binary: 13.3 MB without the feature, 15.5 MB with it.
The 77 tests of the `termira` binary pass with each engine (`TERMIRA_TEXT_ENGINE=cosmic cargo test -p termira -F cosmic`). Not done: a visual
comparison with `xtask shot`, a real COLRv1 emoji font (none installed; see below for the test font), the GPU atlas run (CI only).

## COLRv1 colour glyphs

When no emoji font with `CBDT` bitmaps is installed (Noto Color Emoji as shipped by some distributions is COLRv1), `FontSet::emoji_glyph` falls back to `font_colr.rs`: the glyph is looked up with the same GSUB sequence handling as the bitmap path, then the paint graph is walked by `skrifa` (`ColorGlyph::paint`, MIT OR Apache-2.0, Google Fontations) into a `ColorPainter` that draws with `tiny-skia` (BSD-3-Clause; clip masks, layers, the 28 composite modes of the specification). Gradients are evaluated per pixel in `font_colr.rs` (linear, two-circle radial, sweep; premultiplied interpolation, pad/repeat/reflect) because tiny-skia 0.11 has no sweep gradient and only the focal radial one. The glyph is painted at 128 ppem on its advance box, then fitted to the cell like the bitmaps. The text colour entry (`0xFFFF`) is white. COLRv0 fonts take the same path.

**Test font**: `crates/termira/testdata/colrv1-test.ttf` (1.3 KB) is generated by `crates/termira/testdata/make_colrv1_font.py` with fontTools (MIT; `python3 -m venv ~/.cache/fonttools-venv && ~/.cache/fonttools-venv/bin/pip install fonttools`). Its 8 glyphs (U+E000..E007) cover solid, linear, radial (one centre and two circles), sweep, transform, composite `SRC_IN` and layers; `font_colr::tests` check pixel colours at known points. Limits: no variable COLRv1 instance (default location only), no clip-box shortcut, no cache of the painted graph; the GPU engine still draws emoji as silhouettes. Cost: `skrifa` + `read-fonts` + `font-types` added to the default build (`tiny-skia` was already there through `winit`); `cargo deny check` passes.

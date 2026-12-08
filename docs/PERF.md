# Performance (milestone 0)

Reference measurements of the **terminal core** (VT parsing and grid), with no rendering or PTY. Machine: AMD Ryzen 9 9950X,
Linux, `release` profile. Reproduce: `cargo run --release -p termira-term --example bench`. To redo at every milestone;
a regression of more than 10% must be explained in the commit.



## Parse throughput (VT -> grid), 64 MiB per load, 64 KiB blocks

| load | grid | throughput |
|---|---|---|
| ascii | 80x24 | 109 MiB/s |
| sgr | 80x24 | 207 MiB/s |
| unicode | 80x24 | 190 MiB/s |
| ascii | 200x50 | 122 MiB/s |
| sgr | 200x50 | 193 MiB/s |
| unicode | 200x50 | 166 MiB/s |

## Latency of a small write (1 byte, like the echo of a keystroke)

median 20 ns, p99 31 ns, p99.9 110 ns (parsing alone; display latency depends on the screen and the compositor: not measured here)

## Scrollback memory

| lines | added RSS | bytes per line |
|---|---|---|
| 10000 | 46 MiB | 4899 |
| 100000 | 462 MiB | 4853 |
| 1000000 | 4624 MiB | 4848 |

## Reading

* **Throughput**: from 100 to 200 MiB/s depending on the load, far above what a shell or a program produces. The bottleneck will be
  rendering and the PTY, not parsing.
* **Parse latency**: on the order of 20 ns per keystroke. Real latency (key -> pixel) depends on the display and the
  compositor and **is not measured**: it needs a hardware bench (camera or sensor), not available here.
* **Scrollback: the weak point.** About **4.8 KiB per line** for a 200-column grid (24 bytes per cell,
  lines stored at full width). A scrollback of one million lines costs ~4.6 GiB. This is exactly the memory
  problem the brief targets (goal: 70 to 90% less) and it is handled at milestone 1 (compacted history lines).

## Robustness

`crates/termira-term/tests/robustness.rs`: 300 random streams biased toward escape sequences (variable grid sizes and
resizes) with no panic, and invariance of the result with the stream's split into blocks (200 streams).
Findings: (1) a one-column grid panics the copied Alacritty code; the minimum supported size is therefore
2 columns (guaranteed by `Session::resize`); (2) for **invalid** UTF-8, the screen depends on the split into blocks
(behavior of the upstream `vte` parser); for valid UTF-8 it does not.

## Compacted scrollback (milestone 1)

Compacted history lines: beyond the 128 most recent lines (`HOT_LINES`), a line is replaced by a
byte block (width, occupied length, the line's style table, style/length runs, UTF-8 text; implicit trailing
default cells; see `crates/termira-term/src/grid/pack.rs`). It is re-expanded on demand: write
(`IndexMut`), resize/reflow, ring recycling; on read (`Index`, rendering, search, selection) the decoded
copy is cached until the next write. Lines carrying combining marks, a hyperlink or an
underline color stay at full width. The ring's empty reserve lines now cost only a small block.
Measurements, same machine and same session (`cargo run --release -p termira-term --example bench`, lines of ~75 characters, 200x50 grid):

| lines | before (bytes/line) | after (bytes/line) | gain |
|---|---|---|---|
| 10000 | 4899 | ~111-161 | ~97% |
| 100000 | 4853 | 163 | 96.6% |
| 1000000 | 4848 | 161 | 96.7% (154 MiB instead of 4624 MiB) |

Parse throughput, measured in the same session, before -> after (load where every line enters the history, the worst case):

| load | grid | before | after |
|---|---|---|---|
| ascii | 80x24 | 161 MiB/s | 98 MiB/s |
| sgr | 80x24 | 218 MiB/s | 140 MiB/s |
| unicode | 80x24 | 226 MiB/s | 98 MiB/s |
| ascii | 200x50 | 143 MiB/s | 127 MiB/s |
| sgr | 200x50 | 228 MiB/s | 140 MiB/s |
| unicode | 200x50 | 191 MiB/s | 96 MiB/s |

Cost: from 11% to 55% less throughput on a stream that only scrolls (compacting one line: about 0.3 to 0.5 µs).
That stays far above what a PTY delivers, but exceeds 10%: it is the accepted price of the memory gain. Keystroke
latency is unchanged (20 ns). Known limits: (1) a search or a resize on a very large history
temporarily re-expands the lines walked (until the next write for search); (2) no page
compression yet (RLE/LZ): at ~160 bytes per line the remaining gain would be small.

## Measurements of 2026-11-28 (vtebench-style loads, rendering of one screen)

Parse throughput, `cargo run --release -p termira-term --example bench`, 64 MiB per load:

| load | 80x24 | 200x50 |
|---|---|---|
| ascii | 53 MiB/s | 60 MiB/s |
| sgr | 101 MiB/s | 101 MiB/s |
| unicode | 53 MiB/s | 53 MiB/s |
| scrolling (`line\r\n`) | 70 MiB/s | 69 MiB/s |
| scrolling_in_region (region `1;20r`) | 32 MiB/s | 11 MiB/s |
| dense_cells (one color per cell) | 165 MiB/s | 104 MiB/s |
| cursor_motion | 312 MiB/s | 313 MiB/s |

* **These figures are about half those of the initial table** (ascii 109 MiB/s): this is **not** a code regression. The same bench, run
  on commit `6712a74` (before left/right margins, multiple cursors, OSC 66, file transfer), gives the same values (54, 104 and 53 MiB/s) on
  today's machine, which is slower than the one of the first measurement. Comparing throughputs only makes sense on the same machine.
* The measured weak point: **scrolling inside a region** on a large screen (11 MiB/s at 200x50): each line moves the region's lines by
  swaps. Still far above what a program produces; to watch, not to fix.
* **Software rendering of a screen full of colored text** (200x50, 2000x1100 px, `cargo test --release -p termira frame_time -- --nocapture`): first
  draw (empty glyph cache) 3.3 ms, following draws 2.8 ms, so on the order of 350 frames per second at most for drawing alone.
* **Damage-tracked software rendering** (2026-12-01, same screen, `cargo test --release -p termira damage_frame_time -- --nocapture`, Ryzen 9 9950X): full repaint 2.83 ms; cached, nothing changed 0.16 ms (17x); cached, one row typed 0.49 ms (5.8x); cached, whole screen scrolling (every row changes) 1.38 ms (2.1x, the fingerprints and the band copy are the cost). Translucent panes (the backdrop under the pane is compared band by band), panes with a background image (sampled at the window position) and OSC 66 text (each block is a unit hashed into every row it covers) are incremental too (2026-12-01); only recorded GPU frames are always drawn in full. Correctness: `render::damage::tests` compare with `draw_term` pixel for pixel. GPU damage tracking is not measured (lavapipe timings mean nothing).
* **`cosmic` text engine** (`TERMIRA_TEXT_ENGINE=cosmic`, build with `--features cosmic`): same test, 3 runs each: next draw 2.71 to 2.75 ms (fontdue 2.70 to 2.83 ms), first draw 3.5 to 3.8 ms (fontdue 3.3 to 4.4 ms). Ratio about 1.0, well under the 1.5 limit; see `docs/FONTS.md`.
* **Still not measured**: end-to-end key → pixel latency (compositor, screen): it needs a hardware bench.

## Load of the real application (2026-11-28, release binary, virtual KWin, 1000x500)

Measured by sampling `/proc/PID` every 2 s during a scenario: idle, `seq 1 3000000` in the pane, 40 tab open/close cycles, then 10 windows open in the same process.

| phase | CPU | resident memory |
|---|---|---|
| idle (one window, one shell) | 0.0 to 0.5% | 90 MiB |
| massive output (3 million lines) | peaks at 38% for a few seconds, then 0% | + 25 MiB (bounded history) |
| 40 × (tab opened, tab closed) | 0.5% | stable at 115 MiB, no growth, 4 to 5 threads |
| 10 windows added | 1 to 11% while opening, then 0% | 169 MiB (about 8 MiB per window) |

**Bug found and fixed**: each window reread and duplicated the fonts (parsed by fontdue and termira-font): 10 windows cost **1,118 MiB**. A process-wide cache (`FONT_CACHE`, `SHAPE_CACHE`) now shares them: **169 MiB**, seven times less.

Memory errors: library tests (`termira-term`, `termira-unicode`, `termira-gfx`, `termira-font`, `termira-xfer`, `termira-blocks`, `termira-tmux`, `termira-mux`, `termira-conn`, `termira-conformance`, `termira-layout`, `termira-agent`) under AddressSanitizer (Rust nightly, leak detection included): 62 suites, 0 error. The `unsafe` blocks (about sixty, mostly `pty`, `keeper`, serial binding, daemon) are therefore exercised by these tests with no error detected; the full application itself has not been run under AddressSanitizer.

## Memory of the application at idle (2026-12-04, release binary, one window, one shell, empty configuration)

Resident memory (`VmRSS`) four seconds after start, three runs each, KDE Plasma Wayland, x86_64:

| Build | RSS | of which heap |
|---|---|---|
| 1.2.0 (installed package) | 102.4 MB | — |
| 1.3.0 | 102.5 MB | 75.6 MB |
| 1.3.0, `scrollback_lines = 0` | 102.5 MB | 75.7 MB |
| 1.3.0, no tab bar, no title bars, no accessibility | 102.5 MB | 75.7 MB |
| 1.3.0, `font_family = "DejaVu Sans Mono"` | 92.5 MB | 65.5 MB |
| 1.3.0, `renderer = "software"` | 102.6 MB | — |

1.3.0 adds nothing measurable (+0.1 MB: the WezTerm importer and the Aider patterns are only in the binary). The heap is
mostly font data: font files are read whole into memory (`Font::from_bytes(std::fs::read(…))`), and the face chosen for
`monospace` plus its fallbacks weigh tens of megabytes; scrollback, renderer and interface elements barely count at start.
Next step (roadmap): map font files instead of reading them, and load fallback faces only when a missing glyph asks for one.

## GPU renderer and window transparency (2026-12-06, 1.3.1)

Release binaries, virtual KWin (`xtask shot`), window 1200x800, `/bin/sh`, sampled from `/proc` (RSS after 7 s idle, CPU over
5 s idle, CPU over 8 s while `seq 1 1500000` scrolls). Machine: Ryzen 9 9950X (Radeon iGPU, RADV) + RTX 5070 Ti (NVIDIA 615).

| Renderer | GPU | Opacity | RSS | PSS | shared libs | CPU idle | CPU during the flood |
|---|---|---|---|---|---|---|---|
| CPU (`--no-default-features`) | – | 1.0 | 51 MiB | 43 MiB | 11 MiB | 0 % | 0.67 s |
| CPU (`renderer = "software"`, GPU build) | – | 1.0 | 51 MiB | 44 MiB | 11 MiB | 0 % | 0.63 s |
| GPU | NVIDIA (Vulkan) | 1.0 | 186 MiB | 116 MiB | 85 MiB | 0 % | 0.37 s |
| GPU | NVIDIA (Vulkan) | 0.8 | 186 MiB | 116 MiB | 85 MiB | 0 % | 0.37 s |
| GPU | AMD RADV (Vulkan) | 1.0 | 171 MiB | 110 MiB | 87 MiB | 0 % | 0.35 s |
| GPU | AMD RADV (Vulkan) | 0.8 | 165 MiB | 103 MiB | 87 MiB | 0 % | 0.37 s |

- Transparency costs nothing measurable: same memory, same CPU (the compositor does the blending).
- The GPU halves the CPU time while text scrolls; idle stays at 0.
- The GPU's extra memory is mostly the driver: ~85 MiB of shared libraries (counted once for every process using the GPU, see
  PSS) plus its own allocations. The first start after a driver update is heavier once (NVIDIA built its shader cache: 242 MiB
  RSS on that run, 186 MiB on the next ones).
- The GPU build with `renderer = "software"` costs the same as the CPU-only build: wgpu is not loaded until it is used.

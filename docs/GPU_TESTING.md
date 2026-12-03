# Testing the GPU engine without a graphics card

The optional GPU engine (`crates/termira/src/gpu.rs`, cargo feature `gpu`, wgpu) is checked on Mesa's software Vulkan driver, **lavapipe**, so no graphics card is needed. This is the same approach as wgpu's own CI. Status: run in the CI and on a real graphics card (results below).

## How it works

- `Gpu::offscreen(w, h)` creates a headless device (no window, no surface) on the adapter chosen by the environment (`WGPU_BACKEND`, `WGPU_ADAPTER_NAME`, substring of the adapter name) and `Gpu::render_rgba` draws one frame into an `Rgba8Unorm` texture and reads it back.
- `crates/termira/src/gpu_tests.rs` draws the same terminal with the software renderer and with the GPU engine (same recording path as `handler/draw.rs`) and compares both images.
- Run: `WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=llvmpipe TERMIRA_GPU_TESTS=1 cargo test -p termira --features gpu gpu_tests -- --nocapture --test-threads=1`

## Skipping

- Without `TERMIRA_GPU_TESTS=1` every test returns immediately (a plain `cargo test --features gpu` never touches a driver).
- With it set but no adapter or no monospace font, a test prints `SKIP: ...` and passes.
- With `TERMIRA_GPU_REQUIRE=1` (set by the CI) those cases fail instead, so a missing lavapipe cannot give a green run.

## What is covered

| Test | What it checks |
|---|---|
| `gpu_basic_text_matches_software` | text, colours, bold/underline/inverse, box drawing, against the software image |
| `gpu_block_cursor_matches_software` | block cursor colour and image |
| `gpu_selection_matches_software` | selection background and image |
| `gpu_ligature_text_matches_software` | ligature sequences (real ligatures only with a font that has them) |
| `gpu_successive_frames_match_software` | several frames on the same device (atlas reuse, glyphs added later) |
| `gpu_colour_emoji_matches_software` | emoji go through the GPU RGBA atlas: the GPU image keeps the emoji colours and matches the software one (skips without a colour emoji font; fails under `TERMIRA_GPU_REQUIRE=1`) |
| `gpu_draws_the_background_image` | the background image is a GPU texture: a gradient layer shows at the expected pixels and the frame (with and without text) matches software |

Both features are written (colour emoji RGBA atlas, background image texture) and run in the CI and on a real graphics card (results below).

Tolerance: mean absolute error per channel <= 2.0 and at most 1% of pixels off by more than 64 in any channel (blending is integer on the CPU, float on the GPU).

- **User shader and damage tracking** (`gpu_user_shader_inverts_the_scene`, `gpu_incremental_redraw_equals_a_full_replay`): the first runs `data/shaders/invert.wgsl` through the off-screen post pass and checks every pixel is the complement of the plain image, then that removing the shader restores the plain image; the second draws a frame, changes two cells, redraws through the persistent scene with a scissor, and requires pixel equality with a full replay, a damaged area smaller than the window, and zero damage for an identical frame. Both pass (results below).
- The WGSL of user shaders is also validated **without a GPU** by `naga` in `shader::tests` (`cargo test -p termira --features gpu shader::`), which is safe to run anywhere.

## Custom shaders (`appearance.shader`)

A file defining `fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32>` (premultiplied alpha out). `scene(uv)` samples the terminal image. Termira adds the bindings, the vertex stage and the entry point, validates the module with `naga`, and on any error prints it and runs without the effect. `time` advances only when a frame is drawn. The config is re-read on reload. Examples: `data/shaders/crt.wgsl`, `data/shaders/invert.wgsl`.

## What is not covered

- **Performance**: lavapipe runs on the CPU. No timing is taken or meaningful.
- Lavapipe is **not a real GPU**: driver bugs, precision, synchronisation, surface/swapchain handling (the window path, `Gpu::new`), present modes, transparency (`CompositeAlphaMode`) and HiDPI are not exercised. Only the offscreen render target path runs.
- DECDWL/DECDHL on GPU, images (Kitty/Sixel) and OSC 66 on GPU are not tested (they are not recorded on the GPU path).
- Other backends (GL, Metal) are not run by these tests. Metal was seen by hand on an Apple M3 Pro (macOS 27, 2026-12-02: "GPU renderer on Apple M3 Pro", same grid as the software renderer); not on the AMD or Intel GPUs of Intel Macs.

## Known lavapipe problems

- It can hang or be very slow with a large number of threads or on a loaded node: the workflow runs one test thread, bounds the test step to 20 minutes and runs one job at a time (`max-parallel: 1`, `cancel-in-progress: false`).
- Old Mesa (Debian 12, 22.x) has less complete Vulkan support; the job uses Debian 13.
- `WGPU_ADAPTER_NAME=llvmpipe` matches the lavapipe adapter name ("llvmpipe (LLVM ...)"); `vulkaninfo --summary` in the job log shows the real name. If another ICD is present the filter keeps the tests on the software one.

## Reading the diffs

On a mismatch a test writes three PPM files to `$TERMIRA_GPU_DIFF_DIR` (`/tmp/gpu-diff` in the workflow; `target/gpu-diff` by default), uploaded as the `gpu-diff` artifact when the job fails:

- `NAME-software.ppm`: software renderer, `NAME-gpu.ppm`: GPU engine,
- `NAME-diff.ppm`: absolute difference per channel, amplified x4 (black = identical; bright spots = glyph edges or missing elements).

Convert with `convert x.ppm x.png` or open directly in most viewers. The log line `NAME: mae X, bad pixels Y%` gives the numbers. The emoji test always keeps its images as a visual record.

## Result on a software Vulkan driver (2026-12-01)

CI run: adapter `llvmpipe (LLVM 19.1.7, 256 bits)`, Vulkan 1.4.309. **9 passed, 0 failed, 0 ignored**: basic text, block cursor, selection, successive frames, ligatures, colour emoji, background image, incremental redraw equal to a full replay, and the user shader. This is a real Vulkan driver but a software one: no physical graphics card was used.

## Result on a real graphics card (2026-12-01)

Local run, headless (off-screen texture, no window, no display involved): `WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=NVIDIA TERMIRA_GPU_TESTS=1 cargo test -p termira --features gpu gpu_tests -- --test-threads=1`. Adapter `NVIDIA GeForce RTX 5070 Ti`, driver 620.73.04, Vulkan 1.4. **9 passed, 0 failed, 0 ignored** in 1.5 s: the same nine tests as in the CI.

//! Headless GPU engine tests (feature `gpu`, `cargo test -p termira --features gpu gpu_tests -- --nocapture`).
//!
//! They draw the same terminal twice, once with the software renderer and once recorded and replayed by
//! [`Gpu`] on an off-screen texture, then compare the two images with a tolerance. See `docs/GPU_TESTING.md`.
//!
//! Skipping: the tests do nothing (and pass) unless `TERMIRA_GPU_TESTS=1` is set, so a plain `cargo test` never
//! touches a graphics driver. With the variable set but no adapter (or no font) they also skip, unless
//! `TERMIRA_GPU_REQUIRE=1` (the CI workflow), which turns a missing adapter or font into a failure.
//! The adapter is chosen by `WGPU_BACKEND` / `WGPU_ADAPTER_NAME` (the workflow forces Mesa lavapipe).
//! On a mismatch the images go to `$TERMIRA_GPU_DIFF_DIR` (default `target/gpu-diff`) as PPM files.

use crate::gpu::Gpu;
use crate::render::{BgLayer, Frame, PaneStyle, Painter, Px, draw_term};
use termira_config::theme::Theme;
use termira_term::event::VoidListener;
use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point, Side};
use termira_term::selection::{Selection, SelectionType};
use termira_term::term::{Config, Term};
use termira_term::vte::ansi::{Processor, StdSyncHandler};

struct Sz(usize, usize);
impl Dimensions for Sz {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

fn required() -> bool {
    std::env::var("TERMIRA_GPU_REQUIRE").is_ok_and(|v| v == "1")
}

/// `None` = skip (message printed); panics instead when `TERMIRA_GPU_REQUIRE=1`.
fn skip_or_fail(why: &str) -> Option<()> {
    if required() {
        panic!("GPU test cannot run: {why}");
    }
    eprintln!("SKIP: {why}");
    None
}

struct Env {
    gpu: Gpu,
    painter: Painter,
    theme: Theme,
    cols: usize,
    rows: usize,
}

fn env(cols: usize, rows: usize) -> Option<Env> {
    if std::env::var("TERMIRA_GPU_TESTS").map_or(true, |v| v != "1") {
        eprintln!("SKIP: TERMIRA_GPU_TESTS=1 not set");
        return None;
    }
    let Ok(painter) = Painter::new("monospace", 14.0, 11.0, 1.0, 1.0) else {
        skip_or_fail("no usable monospace font")?;
        return None;
    };
    let (w, h) = (painter.cw * cols as u32, painter.ch * rows as u32);
    let gpu = match Gpu::offscreen(w, h) {
        Ok(g) => g,
        Err(e) => {
            skip_or_fail(&format!("no GPU adapter: {e}"))?;
            return None;
        }
    };
    eprintln!("GPU adapter: {}", gpu.info.name);
    let theme = termira_config::theme::builtin("default-dark").unwrap();
    Some(Env { gpu, painter, theme, cols, rows })
}

fn term(cols: usize, rows: usize, input: &str) -> Term<VoidListener> {
    let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
    let mut pr: Processor<StdSyncHandler> = Processor::new();
    pr.advance(&mut t, input.as_bytes());
    t
}

fn style<'a>(theme: &'a Theme, cursor_on: bool, bg: Option<&'a BgLayer>) -> PaneStyle<'a> {
    PaneStyle {
        theme, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: true, cursor_on, cursor_shape: None,
        dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg,
    }
}

/// An RGBA8 image (opaque), rows packed.
struct Img {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

impl Img {
    fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let o = (y * self.w + x) * 4;
        [self.rgba[o], self.rgba[o + 1], self.rgba[o + 2]]
    }
}

/// Draws the terminal with the software renderer and with the GPU engine.
fn both(e: &mut Env, t: &Term<VoidListener>, cursor_on: bool, bg: Option<&BgLayer>) -> (Img, Img) {
    let area = Px::new(0, 0, (e.painter.cw as usize * e.cols) as i32, (e.painter.ch as usize * e.rows) as i32);
    let (w, h) = (area.w as usize, area.h as usize);
    let st = style(&e.theme, cursor_on, bg);

    let mut sw = Frame::new(w, h);
    draw_term(&mut sw, &mut e.painter, t, area, &st);
    let soft = Img { w, h, rgba: sw.pix.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect() };

    // Same sequence as `handler/draw.rs` for the GPU path.
    let mut gf = Frame::new(w, h);
    gf.recording = true;
    gf.cmds.clear();
    gf.generation = e.painter.cache.generation;
    draw_term(&mut gf, &mut e.painter, t, area, &st);
    gf.generation = e.painter.cache.generation;
    let rgba = e.gpu.render_rgba(&mut gf, [0.0, 0.0, 0.0, 1.0]).expect("off-screen render");
    assert_eq!(rgba.len(), w * h * 4);
    (soft, Img { w, h, rgba })
}

struct Diff {
    mae: f64,
    bad_fraction: f64,
}

fn diff(a: &Img, b: &Img) -> Diff {
    let n = a.w * a.h;
    let (mut sum, mut bad) = (0u64, 0usize);
    for i in 0..n {
        let mut worst = 0i32;
        for c in 0..3 {
            let d = (a.rgba[i * 4 + c] as i32 - b.rgba[i * 4 + c] as i32).abs();
            sum += d as u64;
            worst = worst.max(d);
        }
        if worst > 64 {
            bad += 1;
        }
    }
    Diff { mae: sum as f64 / (n * 3) as f64, bad_fraction: bad as f64 / n as f64 }
}

fn write_ppm(path: &std::path::Path, img: &Img, f: impl Fn(usize) -> [u8; 3]) {
    let mut out = format!("P6\n{} {}\n255\n", img.w, img.h).into_bytes();
    for i in 0..img.w * img.h {
        out.extend_from_slice(&f(i));
    }
    let _ = std::fs::write(path, out);
}

/// Saves `<name>-software.ppm`, `<name>-gpu.ppm` and `<name>-diff.ppm` (differences amplified x4).
fn dump(name: &str, soft: &Img, gpu: &Img) {
    let dir = std::path::PathBuf::from(std::env::var("TERMIRA_GPU_DIFF_DIR").unwrap_or_else(|_| "target/gpu-diff".into()));
    let _ = std::fs::create_dir_all(&dir);
    write_ppm(&dir.join(format!("{name}-software.ppm")), soft, |i| [soft.rgba[i * 4], soft.rgba[i * 4 + 1], soft.rgba[i * 4 + 2]]);
    write_ppm(&dir.join(format!("{name}-gpu.ppm")), gpu, |i| [gpu.rgba[i * 4], gpu.rgba[i * 4 + 1], gpu.rgba[i * 4 + 2]]);
    write_ppm(&dir.join(format!("{name}-diff.ppm")), soft, |i| {
        let d = |c: usize| ((soft.rgba[i * 4 + c] as i32 - gpu.rgba[i * 4 + c] as i32).unsigned_abs() * 4).min(255) as u8;
        [d(0), d(1), d(2)]
    });
}

/// Asserts the two images are close (mean absolute error per channel and share of pixels off by more than 64).
fn assert_close(name: &str, soft: &Img, gpu: &Img, max_mae: f64, max_bad: f64) {
    let d = diff(soft, gpu);
    eprintln!("{name}: mae {:.3}, bad pixels {:.3}%", d.mae, d.bad_fraction * 100.0);
    if d.mae > max_mae || d.bad_fraction > max_bad {
        dump(name, soft, gpu);
        panic!("{name}: GPU differs from software (mae {:.3} > {max_mae}, or bad {:.4} > {max_bad}); images in $TERMIRA_GPU_DIFF_DIR", d.mae, d.bad_fraction);
    }
}

const MAE: f64 = 2.0;
const BAD: f64 = 0.01;

#[test]
fn gpu_basic_text_matches_software() {
    let Some(mut e) = env(40, 6) else { return };
    let t = term(40, 6, "\x1b[?25l\x1b[31mred\x1b[0m \x1b[1;4mbold\x1b[0m \x1b[3mitalic\x1b[0m ┌─┐ █▄ \x1b[7minv\x1b[0m\r\n\x1b[38;2;10;200;250mtruecolor\x1b[0m hello, world 0123456789");
    let (soft, gpu) = both(&mut e, &t, false, None);
    let bgp = soft.px(soft.w - 1, soft.h - 1);
    assert!((0..soft.w * soft.h).any(|i| soft.px(i % soft.w, i / soft.w) != bgp), "the software image is empty");
    assert!((0..gpu.w * gpu.h).any(|i| gpu.px(i % gpu.w, i / gpu.w) != bgp), "the GPU image is empty");
    assert_close("text", &soft, &gpu, MAE, BAD);
}

#[test]
fn gpu_block_cursor_matches_software() {
    let Some(mut e) = env(20, 4) else { return };
    let t = term(20, 4, "abc\r\nde");
    let (soft, gpu) = both(&mut e, &t, true, None);
    // The cursor cell (column 2, line 1) must be in the cursor colour on both sides.
    let (cx, cy) = (e.painter.cw as usize * 2 + 2, e.painter.ch as usize + 2);
    let c = e.theme.cursor;
    for (n, img) in [("software", &soft), ("gpu", &gpu)] {
        let p = img.px(cx, cy);
        let near = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 8;
        // The cursor cell may hold a glyph drawn over it: look at a corner of the cell instead.
        let corner = img.px(e.painter.cw as usize * 2 + 1, e.painter.ch as usize + 1);
        assert!(near(corner[0], c.0) && near(corner[1], c.1) && near(corner[2], c.2), "{n}: cursor colour {corner:?} vs {c:?} (centre {p:?})");
    }
    assert_close("cursor", &soft, &gpu, MAE, BAD);
}

#[test]
fn gpu_selection_matches_software() {
    let Some(mut e) = env(30, 4) else { return };
    let mut t = term(30, 4, "\x1b[?25lselect this text\r\nand this line too");
    let mut sel = Selection::new(SelectionType::Simple, Point::new(Line(0), Column(7)), Side::Left);
    sel.update(Point::new(Line(1), Column(5)), Side::Right);
    t.selection = Some(sel);
    let (soft, gpu) = both(&mut e, &t, false, None);
    let sb = e.theme.selection_bg;
    let (x, y) = (e.painter.cw as usize * 12 + 1, 1);
    for (n, img) in [("software", &soft), ("gpu", &gpu)] {
        let p = img.px(x, y);
        let near = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 8;
        assert!(near(p[0], sb.0) && near(p[1], sb.1) && near(p[2], sb.2), "{n}: selection background {p:?} vs {sb:?}");
    }
    assert_close("selection", &soft, &gpu, MAE, BAD);
}

/// Colour emoji go through the GPU's RGBA atlas: the image must carry the emoji's colours (not the text colour) and match the software one.
#[test]
fn gpu_colour_emoji_matches_software() {
    let Some(mut e) = env(10, 3) else { return };
    let t = term(10, 3, "\x1b[?25l\u{1F600}\u{1F34E}");
    let (soft, gpu) = both(&mut e, &t, false, None);
    let colours = |img: &Img| {
        let mut set = std::collections::HashSet::new();
        for y in 0..e.painter.ch as usize {
            for x in 0..(2 * e.painter.cw as usize * 2).min(img.w) {
                let p = img.px(x, y);
                set.insert((p[0] >> 5, p[1] >> 5, p[2] >> 5));
            }
        }
        set.len()
    };
    let (cs, cg) = (colours(&soft), colours(&gpu));
    eprintln!("emoji: distinct colours (3 bits per channel), software {cs}, GPU {cg}");
    if cs <= 6 {
        eprintln!("SKIP: no colour emoji font installed, the software image has no colour either");
        if required() {
            panic!("TERMIRA_GPU_REQUIRE=1 but no colour emoji font (install fonts-noto-color-emoji)");
        }
        return;
    }
    dump("emoji", &soft, &gpu); // always kept: visual record
    assert!(cg > 6 && cg * 2 >= cs, "GPU emoji have {cg} colours, software {cs}: the RGBA atlas is not drawing colour");
    assert_close("emoji", &soft, &gpu, MAE, BAD);
}

/// The background image is a GPU texture: a gradient layer must appear at the same pixels as in the software image.
#[test]
fn gpu_draws_the_background_image() {
    let Some(mut e) = env(20, 4) else { return };
    let (w, h) = (e.painter.cw as usize * 20, e.painter.ch as usize * 4);
    let rgb = (0..w * h).flat_map(|i| [((i % w) * 255 / w) as u8, ((i / w) * 255 / h) as u8, 40u8]).collect();
    let layer = BgLayer::new(w, h, rgb);
    let t = term(20, 4, "\x1b[?25l");
    let (soft, gpu) = both(&mut e, &t, false, Some(&layer));
    for (x, y) in [(w - 1, h - 1), (w / 2, h / 2), (3, h - 2)] {
        let (s, g) = (soft.px(x, y), gpu.px(x, y));
        let want = [(x * 255 / w) as u8, (y * 255 / h) as u8, 40];
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(p, q)| (*p as i32 - q as i32).abs() <= 6);
        assert!(near(s, want), "software image pixel ({x},{y}) {s:?}, expected about {want:?}");
        assert!(near(g, want), "GPU image pixel ({x},{y}) {g:?}, expected about {want:?}: the background texture is not drawn");
    }
    assert_close("background-image", &soft, &gpu, MAE, BAD);
    // Text over the image still matches.
    let t = term(20, 4, "\x1b[?25lover the image");
    let (soft, gpu) = both(&mut e, &t, false, Some(&layer));
    assert_close("background-image-text", &soft, &gpu, MAE, BAD);
}

/// Two frames in a row on the same device (atlas reuse, glyphs added later): each must match the software image.
/// The whole frame is replayed each time today; a real incremental test (partial redraw) will go here later.
#[test]
fn gpu_successive_frames_match_software() {
    let Some(mut e) = env(30, 4) else { return };
    let t1 = term(30, 4, "\x1b[?25lfirst frame abc");
    let (s1, g1) = both(&mut e, &t1, false, None);
    assert_close("frame1", &s1, &g1, MAE, BAD);
    let t2 = term(30, 4, "\x1b[?25lsecond frame xyz ABC \x1b[32mgreen\x1b[0m");
    let (s2, g2) = both(&mut e, &t2, false, None);
    assert_close("frame2", &s2, &g2, MAE, BAD);
    let (s3, g3) = both(&mut e, &t1, false, None);
    assert_close("frame3-back-to-first", &s3, &g3, MAE, BAD);
}

/// Ligatures are shaped per line by `termira-font` before drawing, so the GPU replays the same glyphs: it must match the software image.
/// With a font without ligatures (DejaVu) the test is only a second text comparison; with Fira Code or similar it covers GSUB output.
#[test]
fn gpu_ligature_text_matches_software() {
    let Some(mut e) = env(30, 3) else { return };
    let t = term(30, 3, "\x1b[?25l-> => != == === <= >= :: |> www\r\nfn main() { a <- b }");
    let (soft, gpu) = both(&mut e, &t, false, None);
    assert_close("ligatures", &soft, &gpu, MAE, BAD);
}

/// Records the terminal like `both` does for the GPU path and renders it on `e.gpu` (the device state, shader and scene are kept).
fn gpu_only(e: &mut Env, t: &Term<VoidListener>) -> Img {
    let area = Px::new(0, 0, (e.painter.cw as usize * e.cols) as i32, (e.painter.ch as usize * e.rows) as i32);
    let (w, h) = (area.w as usize, area.h as usize);
    let st = style(&e.theme, false, None);
    let mut gf = Frame::new(w, h);
    gf.recording = true;
    gf.generation = e.painter.cache.generation;
    draw_term(&mut gf, &mut e.painter, t, area, &st);
    let rgba = e.gpu.render_rgba(&mut gf, [0.0, 0.0, 0.0, 1.0]).expect("off-screen render");
    Img { w, h, rgba }
}

/// A user shader runs in the off-screen pass: `data/shaders/invert.wgsl` turns every opaque pixel into its complement.
#[test]
fn gpu_user_shader_inverts_the_scene() {
    let Some(mut e) = env(30, 4) else { return };
    let t = term(30, 4, "\x1b[?25l\x1b[31mred\x1b[0m hello\r\n\x1b[7mreverse\x1b[0m");
    let plain = gpu_only(&mut e, &t);
    e.gpu.set_shader(Some(include_str!("../../../data/shaders/invert.wgsl"))).expect("the shader compiles");
    let inverted = gpu_only(&mut e, &t);
    let mut worst = 0i32;
    for i in 0..plain.w * plain.h {
        for c in 0..3 {
            worst = worst.max((255 - plain.rgba[i * 4 + c] as i32 - inverted.rgba[i * 4 + c] as i32).abs());
        }
    }
    assert!(worst <= 2, "inverted image is not the complement (worst channel error {worst})");
    // Removing the shader gives the original image back.
    e.gpu.set_shader(None).unwrap();
    let again = gpu_only(&mut e, &t);
    let d = diff(&plain, &again);
    assert!(d.mae < 0.01, "without shader the image must be the plain one (mae {})", d.mae);
}

/// Damage tracking: a frame redrawn through the persistent scene and a scissor is identical to a full replay, and touches less.
#[test]
fn gpu_incremental_redraw_equals_a_full_replay() {
    let Some(mut e) = env(40, 10) else { return };
    let mut t = term(40, 10, "\x1b[?25l first line\r\nsecond line\r\nthird line");
    let mut pr: Processor<StdSyncHandler> = Processor::new();
    e.gpu.set_incremental(true);
    let _ = gpu_only(&mut e, &t);
    assert_eq!(e.gpu.last_damage_px, (e.painter.cw as usize * 40 * e.painter.ch as usize * 10) as u64, "the first frame is drawn in full");
    pr.advance(&mut t, b"\x1b[5;3Hchanged\x1b[8;1H\x1b[44mblue\x1b[0m");
    let inc = gpu_only(&mut e, &t);
    let damaged = e.gpu.last_damage_px;
    let full_px = (inc.w * inc.h) as u64;
    assert!(damaged > 0 && damaged < full_px, "partial redraw expected, got {damaged} of {full_px} pixels");
    let unchanged = gpu_only(&mut e, &t);
    assert_eq!(e.gpu.last_damage_px, 0, "an identical frame redraws nothing");
    assert_eq!(unchanged.rgba, inc.rgba);
    e.gpu.set_incremental(false);
    let full = gpu_only(&mut e, &t);
    assert_eq!(inc.rgba, full.rgba, "incremental image differs from a full replay");
}

/// Tab bar (labels from a tab template, without numbers) and status bar, drawn by `ui` the same way as in `handler/draw.rs`.
fn bars(f: &mut Frame, p: &mut Painter, theme: &Theme, w: i32, h: i32) {
    let chrome = crate::ui::Chrome::from_theme(theme);
    let tb = crate::ui::tab_bar_height(p);
    let tabs = vec![
        crate::ui::TabInfo { label: "1: src [main]".into(), numbered: false, activity: false },
        crate::ui::TabInfo { label: "2: logs".into(), numbered: false, activity: true },
    ];
    let mut hits = Vec::new();
    crate::ui::draw_tab_bar(f, p, &chrome, Px::new(0, 0, w, tb), &tabs, 0, None, &mut hits);
    // Colours from the theme or the configuration, and an underlined clickable variable, like `handler/draw.rs`.
    let (left, ls) = termira_config::template::expand_spans("{cwd} exit=1 — a long left part that gets cut", |_| Some("/home/u/projet/src".into()));
    let (right, rs) = termira_config::template::expand_spans("{git_branch}  10:25", |_| Some("main".into()));
    let clickable = |n: &str| n == "git_branch";
    let view = crate::ui::StatusView {
        left: &left,
        right: &right,
        left_spans: &ls,
        right_spans: &rs,
        fg: Some(termira_config::Rgb(0x20, 0x20, 0x20)),
        bg: Some(termira_config::Rgb(0xe8, 0xc8, 0x70)),
        clickable: &clickable,
        top: false,
    };
    crate::ui::draw_status_bar(f, p, &chrome, Px::new(0, h - tb, w, tb), &view, &mut hits);
}

#[test]
fn gpu_tab_and_status_bars_match_software() {
    let Some(mut e) = env(60, 8) else { return };
    let (w, h) = ((e.painter.cw * 60) as i32, (e.painter.ch * 8) as i32);
    let mut sw = Frame::new(w as usize, h as usize);
    bars(&mut sw, &mut e.painter, &e.theme, w, h);
    let soft = Img { w: w as usize, h: h as usize, rgba: sw.pix.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect() };
    let mut gf = Frame::new(w as usize, h as usize);
    gf.recording = true;
    gf.cmds.clear();
    gf.generation = e.painter.cache.generation;
    bars(&mut gf, &mut e.painter, &e.theme, w, h);
    gf.generation = e.painter.cache.generation;
    let rgba = e.gpu.render_rgba(&mut gf, [0.0, 0.0, 0.0, 1.0]).expect("off-screen render");
    let gpu = Img { w: w as usize, h: h as usize, rgba };
    // Something is drawn in both bars on both sides.
    let tb = crate::ui::tab_bar_height(&e.painter) as usize;
    for img in [&soft, &gpu] {
        let row_varies = |y: usize| (0..img.w).any(|x| img.px(x, y) != img.px(0, y));
        assert!((0..tb).any(row_varies), "tab bar empty");
        assert!((img.h - tb..img.h).any(row_varies), "status bar empty");
    }
    assert_close("bars", &soft, &gpu, MAE, BAD);
}

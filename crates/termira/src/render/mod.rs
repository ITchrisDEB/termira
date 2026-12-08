//! Software renderer: pixel image (premultiplied ARGB), text, terminal grid and scrollbar.
//! Drawing is done in premultiplied ARGB so the window can be translucent.

mod frame;
mod painter;
mod bgimage;
mod blocks;
mod images;
mod sized;
mod term;
mod damage;
mod extras;
#[cfg(unix)]
mod predict;

pub use frame::*;
pub use painter::*;
pub use bgimage::{BgCache, BgLayer};
pub use blocks::{compact_folds, draw_block_gutter, fold_rows, real_row};
pub use images::draw_images;
pub use sized::draw_watermark;
pub use term::*;
pub use damage::{draw_term_cached, RowCache};
#[cfg(unix)]
pub use predict::draw_predictions;
pub use extras::{draw_line_times, draw_status_line, follow_cursor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Px {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Px {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Px {
        Px { x, y, w, h }
    }

    /// This rectangle without the `holes`, as rectangles that do not overlap (horizontal bands). A translucent window paints its
    /// background only around the panes: each pane paints its own, and two layers of 50 % would make 75 %.
    pub fn minus(self, holes: &[Px]) -> Vec<Px> {
        let holes: Vec<Px> = holes.iter().filter(|h| h.w > 0 && h.h > 0).copied().collect();
        let mut ys = vec![self.y, self.y + self.h];
        for h in &holes {
            ys.extend([h.y.clamp(self.y, self.y + self.h), (h.y + h.h).clamp(self.y, self.y + self.h)]);
        }
        ys.sort_unstable();
        ys.dedup();
        let mut out = Vec::new();
        for band in ys.windows(2) {
            let (y0, y1) = (band[0], band[1]);
            if y1 <= y0 {
                continue;
            }
            let mut cover: Vec<(i32, i32)> = holes.iter().filter(|h| h.y <= y0 && h.y + h.h >= y1).map(|h| (h.x, h.x + h.w)).collect();
            cover.sort_unstable();
            let mut x = self.x;
            for (a, b) in cover {
                if a > x {
                    out.push(Px::new(x, y0, a.min(self.x + self.w) - x, y1 - y0));
                }
                x = x.max(b);
            }
            if x < self.x + self.w {
                out.push(Px::new(x, y0, self.x + self.w - x, y1 - y0));
            }
        }
        out.retain(|r| r.w > 0 && r.h > 0);
        out
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x as f32 && x < (self.x + self.w) as f32 && y >= self.y as f32 && y < (self.y + self.h) as f32
    }
}

/// A recorded drawing command (GPU path).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub enum DrawCmd {
    Rect { x: i32, y: i32, w: i32, h: i32, rgba: [u8; 4] },
    /// Glyph coverage bitmap identified by `key`, already clipped: `(sx, sy)` is the offset into
    /// the bitmap and `(w, h)` the visible size.
    Glyph { key: GlyphKey, x: i32, y: i32, sx: i32, sy: i32, w: i32, h: i32, rgb: [u8; 3] },
    /// Colour (RGBA) bitmap, e.g. an emoji, drawn with its own colours; same clipping fields as `Glyph`.
    ColorGlyph { key: GlyphKey, x: i32, y: i32, sx: i32, sy: i32, w: i32, h: i32 },
    /// Part of the window-sized background layer `id` (layer pixel = window pixel) at `alpha`.
    Image { id: u64, x: i32, y: i32, w: i32, h: i32, alpha: u8 },
}

/// Identity of a glyph bitmap: (cache generation, data pointer, width, height).
pub type GlyphKey = (u64, usize, usize, usize);


#[cfg(test)]
mod minus_tests {
    use super::Px;

    #[test]
    fn rect_minus_panes_covers_the_rest_once() {
        let win = Px::new(0, 0, 100, 50);
        let panes = [Px::new(10, 10, 40, 30), Px::new(55, 10, 40, 30)];
        let parts = win.minus(&panes);
        let area: i32 = parts.iter().map(|r| r.w * r.h).sum();
        assert_eq!(area, 100 * 50 - 2 * 40 * 30);
        for y in 0..50 {
            for x in 0..100 {
                let n = parts.iter().filter(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h).count();
                let hole = panes.iter().any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
                assert_eq!(n, usize::from(!hole), "({x},{y})");
            }
        }
        assert_eq!(win.minus(&[]), vec![win]);
        assert!(win.minus(&[win]).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_term::grid::Dimensions;
    use termira_term::term::Term;
    use termira_term::event::VoidListener;
    use termira_term::term::Config;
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

    /// A combining accent (U+0301) adds pixels to the base; a joiner or a variation selector adds none.
    #[test]
    fn combining_marks_are_drawn_over_the_base() {
        let Ok(mut p) = Painter::new("monospace", 14.0, 11.0, 1.0, 1.0) else { return };
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let ink = |text: &str, p: &mut Painter| -> usize {
            let mut t = Term::new(Config::default(), &Sz(10, 2), VoidListener);
            let mut pr: Processor<StdSyncHandler> = Processor::new();
            pr.advance(&mut t, format!("\r\n{text}").as_bytes());
            let area = Px::new(0, 0, (p.cw * 10) as i32, (p.ch * 2) as i32);
            let mut f = Frame::new(area.w as usize, area.h as usize);
            let st = PaneStyle {
                theme: &th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: false, cursor_on: false, cursor_shape: None,
                dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg: None,
            };
            draw_term(&mut f, p, &t, area, &st);
            let bg = f.pix[0];
            f.pix.iter().filter(|x| **x != bg).count()
        };
        let plain = ink("e", &mut p);
        let accented = ink("e\u{0301}", &mut p);
        let with_zwj = ink("e\u{200D}", &mut p);
        assert!(accented > plain, "accent not drawn: {plain} -> {accented}");
        assert_eq!(with_zwj, plain, "a ZWJ must draw nothing");
    }

    /// A Sixel image reaches the pixels (iTerm2 images go through the same display path).
    #[test]
    fn sixel_images_reach_the_pixels() {
        let Ok(p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let mut t = Term::new(Config::default(), &Sz(30, 10), VoidListener);
        t.set_cell_pixel_size(p.cw, p.ch);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        // Sixel: palette 1 = pure red, a band 12 pixels wide by 6 high
        pr.advance(&mut t, b"\x1bPq#1;2;100;0;0#1!12~\x1b\\");
        let items = t.graphics_items();
        assert_eq!(items.len(), 1, "the Sixel did not produce an image");
        let area = Px::new(0, 0, (p.cw * 30) as i32, (p.ch * 10) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        f.fill(area, termira_config::theme::Rgb(0, 0, 0), 255);
        draw_images(&mut f, area, p.cw as i32, p.ch as i32, &items, t.view_top_row());
        let red = f.pix.iter().filter(|x| (**x >> 16) & 0xff > 200 && (**x >> 8) & 0xff < 40 && **x & 0xff < 40).count();
        assert!(red >= 12 * 4, "red pixels: {red}");
    }

    /// A Unicode placeholder (Kitty, `U=1`) reaches the pixels and its glyph is not drawn.
    #[test]
    fn unicode_placeholder_reaches_the_pixels() {
        let Ok(p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let mut t = Term::new(Config::default(), &Sz(30, 10), VoidListener);
        t.set_cell_pixel_size(p.cw, p.ch);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        // 1 x 1 cell image, opaque red, virtual placement, then one placeholder cell (row 0, column 0)
        let px: Vec<u8> = [255u8, 0, 0, 255].repeat(4);
        let b64 = termira_gfx::base64::encode(&px);
        pr.advance(&mut t, format!("\x1b_Ga=T,U=1,i=5,f=32,s=2,v=2,c=1,r=1,q=2;{b64}\x1b\\\x1b[38;2;0;0;5m\u{10EEEE}\u{305}\u{305}").as_bytes());
        let items = t.graphics_items();
        assert_eq!(items.len(), 1);
        let area = Px::new(0, 0, (p.cw * 30) as i32, (p.ch * 10) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        f.fill(area, termira_config::theme::Rgb(0, 0, 0), 255);
        draw_images(&mut f, area, p.cw as i32, p.ch as i32, &items, t.view_top_row());
        let red = f.pix.iter().filter(|x| (**x >> 16) & 0xff > 200 && (**x >> 8) & 0xff < 40 && **x & 0xff < 40).count();
        // square image in a taller cell: letterboxed, cw x cw pixels
        assert!(red as u32 >= p.cw * p.cw * 9 / 10, "red pixels: {red}");
    }

    #[test]
    fn renders_text_and_colours() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let mut t = Term::new(Config::default(), &Sz(40, 6), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        pr.advance(&mut t, "\x1b[31mred\x1b[0m \x1b[1;4mbold\x1b[0m ┌─┐ █▄ 漢字 \x1b[7minv\x1b[0m\r\n\x1b[38;2;10;200;250mtruecolor\x1b[0m".as_bytes());
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw * 40) as i32, (p.ch * 6) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        let st = PaneStyle {
            theme: &th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: true, cursor_on: true, cursor_shape: None,
            dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg: None,
        };
        draw_term(&mut f, &mut p, &t, area, &st);
        // Something other than the background was drawn.
        let bgp = f.pix[f.w * f.h - 1];
        assert!(f.pix.iter().any(|x| *x != bgp));
        if let Ok(path) = std::env::var("TERMIRA_TEST_PPM") {
            std::fs::write(path, f.to_ppm()).unwrap();
        }
    }

    fn orange(px: u32) -> bool {
        let (r, g, b) = ((px >> 16) & 0xff, (px >> 8) & 0xff, px & 0xff);
        r > 220 && (100..160).contains(&g) && b < 40
    }

    /// Draws `input` in a 20 × 4 terminal and returns (image, cell width, cell height).
    fn draw_extra(input: &str, cursor_on: bool) -> Option<(Frame, usize, usize)> {
        let mut p = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0).ok()?;
        let mut t = Term::new(Config::default(), &Sz(20, 4), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        pr.advance(&mut t, input.as_bytes());
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw * 20) as i32, (p.ch * 4) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        let st = PaneStyle {
            theme: &th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: true, cursor_on, cursor_shape: None,
            dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg: None,
        };
        draw_term(&mut f, &mut p, &t, area, &st);
        let (cw, ch) = (p.cw as usize, p.ch as usize);
        Some((f, cw, ch))
    }

    fn count_in(f: &Frame, x0: usize, y0: usize, w: usize, h: usize) -> usize {
        (y0..y0 + h).flat_map(|y| (x0..x0 + w).map(move |x| (x, y))).filter(|&(x, y)| orange(f.pix[y * f.w + x])).count()
    }

    /// An extra block cursor reaches the pixels, inside its cell and nowhere else; the hidden primary cursor does not erase it.
    #[test]
    fn extra_block_cursor_reaches_the_pixels() {
        // Hidden primary cursor (?25l): the extra cursors stay visible.
        let Some((f, cw, ch)) = draw_extra("\x1b[?25l\x1b[>1;2:2:4 q\x1b[>40;2:255:128:0 q", true) else { return };
        let inside = count_in(&f, 3 * cw, ch, cw, ch);
        assert!(inside >= cw * ch * 8 / 10, "orange pixels in the cell: {inside} of {}", cw * ch);
        let total = count_in(&f, 0, 0, f.w, f.h);
        assert_eq!(total, inside, "no orange outside the cell");
    }

    #[test]
    fn extra_beam_and_underline_cursors_are_thin() {
        let Some((f, cw, ch)) = draw_extra("\x1b[>2;2:1:1 q\x1b[>3;2:3:5 q\x1b[>40;2:255:128:0 q", true) else { return };
        let beam = count_in(&f, 0, 0, cw, ch);
        assert!(beam >= 2 * ch / 2 && beam <= cw * ch / 2, "bar: {beam}");
        assert_eq!(count_in(&f, cw / 2 + 2, 0, cw - cw / 2 - 2, ch), 0, "the right half of the cell stays clear");
        let under = count_in(&f, 4 * cw, 2 * ch, cw, ch);
        assert!(under >= cw && under <= cw * ch / 3, "underline: {under}");
        assert_eq!(count_in(&f, 4 * cw, 2 * ch, cw, ch / 2), 0, "the top of the cell stays clear");
    }

    #[test]
    fn extra_cursors_follow_the_blink_phase() {
        let Some((f, _, _)) = draw_extra("\x1b[>1;2:1:1 q\x1b[>40;2:255:128:0 q", false) else { return };
        assert_eq!(count_in(&f, 0, 0, f.w, f.h), 0, "blink off phase: no cursor");
    }

    #[test]
    fn extra_cursor_default_colour_matches_the_main_cursor() {
        let Some((f, cw, ch)) = draw_extra("\x1b[>1;2:1:5 q", true) else { return };
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let want = 0xff00_0000 | (th.cursor.0 as u32) << 16 | (th.cursor.1 as u32) << 8 | th.cursor.2 as u32;
        let n = (0..ch).flat_map(|y| (4 * cw..5 * cw).map(move |x| (x, y))).filter(|&(x, y)| f.pix[y * f.w + x] == want).count();
        assert!(n >= cw * ch * 8 / 10, "primary cursor colour: {n}");
    }

    /// Bounding box (x0, y0, x1, y1) of the pixels that differ from the background in `area`.
    fn ink_box(f: &Frame, bg: u32, area: Px) -> Option<(i32, i32, i32, i32)> {
        let mut b: Option<(i32, i32, i32, i32)> = None;
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                if f.pix[y as usize * f.w + x as usize] != bg {
                    b = Some(match b {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
        }
        b
    }

    fn draw_sized_input(input: &str) -> Option<(Frame, i32, i32, u32)> {
        let mut p = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0).ok()?;
        let mut t = Term::new(Config::default(), &Sz(12, 8), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        pr.advance(&mut t, input.as_bytes());
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw * 12) as i32, (p.ch * 8) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        let st = PaneStyle {
            theme: &th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: true, cursor_on: false, cursor_shape: None,
            dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg: None,
        };
        draw_term(&mut f, &mut p, &t, area, &st);
        let bg = f.pix[f.w * f.h - 1];
        Some((f, p.cw as i32, p.ch as i32, bg))
    }

    /// A character at scale 3 is drawn much larger than an ordinary character, and stays inside its block.
    #[test]
    fn scaled_text_is_drawn_larger() {
        let Some((f, cw, ch, bg)) = draw_sized_input("\x1b[?25l\x1b]66;s=3;W\x07\x1b[6;1HW") else { return };
        let big = ink_box(&f, bg, Px::new(0, 0, 3 * cw, 3 * ch)).expect("ink of the large W");
        let small = ink_box(&f, bg, Px::new(0, 5 * ch, 3 * cw, ch)).expect("ink of the small W");
        let (bh, sh) = (big.3 - big.1 + 1, small.3 - small.1 + 1);
        let (bw, sw) = (big.2 - big.0 + 1, small.2 - small.0 + 1);
        assert!(bh >= sh * 5 / 2, "height: {bh} versus {sh}");
        assert!(bw >= sw * 5 / 2, "width: {bw} versus {sw}");
        assert!(big.2 < 3 * cw && big.3 < 3 * ch, "the text stays inside the 3×3 cell block");
    }

    /// Fractional: half-size text is placed at the bottom (`v=1`) or the right (`h=1`) of the cell.
    #[test]
    fn fractional_text_follows_its_alignment() {
        let Some((f, cw, ch, bg)) = draw_sized_input("\x1b[?25l\x1b]66;n=1:d=2:w=1:v=1:h=1;W\x07\x1b[2;1H\x1b]66;n=1:d=2:w=1;W\x07") else { return };
        let low = ink_box(&f, bg, Px::new(0, 0, cw, ch)).expect("ink at the bottom right");
        assert!(low.1 >= ch / 2 - 1, "bottom: y0 = {} (cell of {ch})", low.1);
        assert!(low.0 >= cw / 2 - 1, "right: x0 = {} (cell of {cw})", low.0);
        let top = ink_box(&f, bg, Px::new(0, ch, cw, ch)).expect("ink at the top left");
        assert!(top.3 < ch + ch / 2 + 1, "top: y1 = {}", top.3);
        assert!(top.2 < cw / 2 + 2, "left: x1 = {}", top.2);
    }

    /// Several characters in a single cell (`w=1`): the text is scaled down to fit.
    #[test]
    fn text_is_shrunk_to_fit_its_width() {
        let Some((f, cw, ch, bg)) = draw_sized_input("\x1b[?25l\x1b]66;n=1:d=2:w=1;abcd\x07") else { return };
        let b = ink_box(&f, bg, Px::new(0, 0, 3 * cw, ch)).expect("ink");
        assert!(b.2 < cw, "the text fits in one cell: x1 = {} for {cw}", b.2);
    }

    /// A block replaces the letter of the top cell: no double drawing.
    #[test]
    fn a_block_hides_the_plain_glyph_under_it() {
        let Some((f, cw, ch, bg)) = draw_sized_input("\x1b[?25l\x1b]66;s=2:w=1; \x07") else { return };
        // Block text: a space → nothing should be drawn in the 2×2 block.
        assert!(ink_box(&f, bg, Px::new(0, 0, 2 * cw, 2 * ch)).is_none());
    }

    /// Measurement: time to draw a screen full of coloured text (software renderer). A wide guard (the aim is to note the order of magnitude, see
    /// `docs/PERF.md`); run with `cargo test --release -p termira frame_time -- --nocapture` to read the numbers.
    #[test]
    fn frame_time_of_a_full_screen() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let (cols, rows) = (200usize, 50usize);
        let mut t = Term::new(Config::default(), &Sz(cols, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        let mut text = String::new();
        for r in 0..rows {
            text.push_str(&format!("\x1b[{};1H", r + 1));
            for c in 0..cols {
                text.push_str(&format!("\x1b[38;5;{}m{}", (r * 7 + c) % 256, (b'a' + ((r + c) % 26) as u8) as char));
            }
        }
        pr.advance(&mut t, text.as_bytes());
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw as usize * cols) as i32, (p.ch as usize * rows) as i32);
        let mut f = Frame::new(area.w as usize, area.h as usize);
        let st = PaneStyle {
            theme: &th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: true, cursor_on: true, cursor_shape: None,
            dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff: 0, bg: None,
        };
        // First draw: fills the glyph cache (counted separately).
        let start = std::time::Instant::now();
        draw_term(&mut f, &mut p, &t, area, &st);
        let cold = start.elapsed();
        let n = 30;
        let start = std::time::Instant::now();
        for _ in 0..n {
            draw_term(&mut f, &mut p, &t, area, &st);
        }
        let warm = start.elapsed() / n;
        eprintln!("software render {cols}x{rows} ({}x{} px): first draw {cold:?}, next draw {warm:?}", area.w, area.h);
        assert!(warm < std::time::Duration::from_millis(500), "a 200x50 screen must not take half a second: {warm:?}");
    }

    /// No-wrap view: a cell 40 columns to the right is only visible once `hoff` brings it into the window, and lands on the left edge.
    #[test]
    fn horizontal_offset_shifts_the_cells_and_cuts_the_rest() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let mut t = Term::new(Config::default(), &Sz(60, 2), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        pr.advance(&mut t, b"\x1b[1;41H\x1b[41m \x1b[0m");
        let th = termira_config::theme::builtin("default-dark").unwrap();
        let area = Px::new(0, 0, (p.cw * 20) as i32, (p.ch * 2) as i32);
        let red = |hoff: usize, p: &mut Painter| -> (usize, bool) {
            let mut f = Frame::new(area.w as usize, area.h as usize);
            let st = PaneStyle {
                theme: &th, opacity: 255, opacity_cells: false, min_contrast: 1.0, bold_is_bright: false, focused: false, cursor_on: false, cursor_shape: None,
                dim: 0.0, padding: 0, matches: &[], marks: &[], current_match: None, hints: &[], hovered_hint: None, flash: false, scrollbar: false, hoff, bg: None,
            };
            draw_term(&mut f, p, &t, area, &st);
            let is_red = |x: u32| ((x >> 16) & 0xff) > 200 && ((x >> 8) & 0xff) < 130 && (x & 0xff) < 140;
            (f.pix.iter().filter(|x| is_red(**x)).count(), is_red(f.pix[1]))
        };
        assert_eq!(red(0, &mut p).0, 0, "column 40 is outside a 20-column window");
        let (n, at_left_edge) = red(40, &mut p);
        assert!(n >= (p.cw * p.ch) as usize / 2, "the red cell must appear: {n}");
        assert!(at_left_edge, "and sit in the first column");
        assert!(red(39, &mut p).0 > 0);
    }
}

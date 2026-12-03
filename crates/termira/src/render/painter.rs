//! `Painter`: fonts, cell metrics and glyph cache.

use termira_config::theme::Rgb as TRgb;

use crate::font::{FontSet, GlyphCache, Style};
use super::{Frame, Px};

/// Fonts + metrics + glyph cache.
pub struct Painter {
    pub fonts: FontSet,
    pub cache: GlyphCache,
    pub px: f32,
    pub cw: u32,
    pub ch: u32,
    pub ascent: i32,
    pub ui_px: f32,
    pub ui_cw: u32,
    pub ui_ch: u32,
    pub ui_ascent: i32,
    pub line_height: f32,
}

impl Painter {
    pub fn new(family: &str, pt: f32, ui_pt: f32, scale: f32, line_height: f32) -> Result<Painter, String> {
        let fonts = FontSet::load(family)?;
        let mut p = Painter {
            fonts,
            cache: GlyphCache::new(),
            px: 0.0,
            cw: 1,
            ch: 1,
            ascent: 1,
            ui_px: 0.0,
            ui_cw: 1,
            ui_ch: 1,
            ui_ascent: 1,
            line_height,
        };
        p.set_sizes(pt, ui_pt, scale);
        Ok(p)
    }

    pub fn set_sizes(&mut self, pt: f32, ui_pt: f32, scale: f32) {
        self.px = (pt * scale * 96.0 / 72.0).max(4.0);
        self.ui_px = (ui_pt * scale * 96.0 / 72.0).max(4.0);
        let (w, h, a) = self.fonts.cell_metrics(self.px, self.line_height);
        self.cw = w;
        self.ch = h;
        self.ascent = a;
        let (w, h, a) = self.fonts.cell_metrics(self.ui_px, 1.25);
        self.ui_cw = w;
        self.ui_ch = h;
        self.ui_ascent = a;
        self.cache.clear();
    }

    pub fn set_family(&mut self, family: &str) -> Result<(), String> {
        if family != self.fonts.family {
            self.fonts = FontSet::load(family)?;
            self.cache.clear();
        }
        Ok(())
    }

    /// Draw UI text at `(x, y)` (top-left); returns the advance in pixels.
    pub fn text(&mut self, f: &mut Frame, x: i32, y: i32, s: &str, c: TRgb, clip: Px) -> i32 {
        let (cw, ch, asc, px) = (self.ui_cw, self.ui_ch, self.ui_ascent, self.ui_px);
        let mut cx = x;
        for g in s.chars() {
            let cells = termira_term::width::char_width(g).max(1) as u8;
            if let Some(gl) = self.cache.get(&mut self.fonts, g, Style::Regular, px, cw, ch, cells) {
                let (gx, gy) = if gl.cell_aligned { (cx, y) } else { (cx + gl.left, y + asc - gl.bottom - gl.h as i32) };
                f.blit(gx, gy, gl.w, gl.h, &gl.data, c, clip);
            }
            cx += (cw * cells as u32) as i32;
        }
        cx - x
    }

    pub fn text_width(&self, s: &str) -> i32 {
        termira_term::width::str_width(s) as i32 * self.ui_cw as i32
    }

    /// Truncate to `max_px` with an ellipsis.
    pub fn fit(&self, s: &str, max_px: i32) -> String {
        let max_cells = (max_px / self.ui_cw as i32).max(0) as usize;
        if termira_term::width::str_width(s) <= max_cells {
            return s.to_string();
        }
        let mut out = String::new();
        let mut w = 0;
        for c in s.chars() {
            let cw = termira_term::width::char_width(c);
            if w + cw + 1 > max_cells {
                break;
            }
            out.push(c);
            w += cw;
        }
        out.push('…');
        out
    }
}


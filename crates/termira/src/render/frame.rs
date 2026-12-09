//! Pixel image (`Frame`): drawing primitives, alpha blending and the command list for the GPU path.

use termira_config::theme::Rgb as TRgb;

use super::{DrawCmd, GlyphKey, Px};

pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub pix: Vec<u32>,
    /// When true, drawing is recorded into `cmds` instead of touching `pix` (GPU rendering).
    pub recording: bool,
    pub cmds: Vec<DrawCmd>,
    /// Generation of the glyph cache the bitmaps being drawn come from.
    pub generation: u64,
    known: std::collections::HashSet<GlyphKey>,
    /// Glyph bitmaps seen for the first time since the last call to [`Frame::take_new_glyphs`].
    new_glyphs: Vec<(GlyphKey, Vec<u8>)>,
    /// Colour (RGBA) bitmaps seen for the first time, for the GPU colour atlas.
    new_colour: Vec<(GlyphKey, Vec<u8>)>,
    /// Background layers drawn while recording (id, width, height, RGB), kept so the GPU can upload each once: one per
    /// image in use (panes whose profiles use different images), the oldest dropped past a few.
    layers: Vec<(u64, usize, usize, Vec<u8>)>,
}

fn colour_hash(data: &[u8]) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h);
    h.finish() as usize
}

#[inline]
fn pack(a: u32, r: u32, g: u32, b: u32) -> u32 {
    a << 24 | r << 16 | g << 8 | b
}

/// Source-over blend of a premultiplied source onto a premultiplied destination.
#[inline]
fn over(dst: u32, sa: u32, sr: u32, sg: u32, sb: u32) -> u32 {
    let inv = 255 - sa;
    let ch = |d: u32, s: u32| (s + (d * inv + 127) / 255).min(255);
    pack(ch(dst >> 24, sa), ch(dst >> 16 & 255, sr), ch(dst >> 8 & 255, sg), ch(dst & 255, sb))
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Frame {
        Frame { w, h, pix: vec![0; w * h], recording: false, cmds: Vec::new(), generation: 0, known: Default::default(), new_glyphs: Vec::new(), new_colour: Vec::new(), layers: Vec::new() }
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        if self.w != w || self.h != h {
            self.w = w;
            self.h = h;
            self.pix.clear();
            self.pix.resize(w * h, 0);
        }
    }

    /// Fill a rectangle with `c` at opacity `alpha` (0..=255).
    pub fn fill(&mut self, r: Px, c: TRgb, alpha: u8) {
        if self.recording {
            if r.w > 0 && r.h > 0 && alpha > 0 {
                self.cmds.push(DrawCmd::Rect { x: r.x, y: r.y, w: r.w, h: r.h, rgba: [c.0, c.1, c.2, alpha] });
            }
            return;
        }
        let (x0, y0) = (r.x.max(0) as usize, r.y.max(0) as usize);
        let (x1, y1) = (((r.x + r.w).max(0) as usize).min(self.w), ((r.y + r.h).max(0) as usize).min(self.h));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let a = alpha as u32;
        let (sr, sg, sb) = (c.0 as u32 * a / 255, c.1 as u32 * a / 255, c.2 as u32 * a / 255);
        for y in y0..y1 {
            let row = &mut self.pix[y * self.w + x0..y * self.w + x1];
            if a == 255 {
                row.fill(pack(255, sr, sg, sb));
            } else {
                for p in row {
                    *p = over(*p, a, sr, sg, sb);
                }
            }
        }
    }

    /// Copy the part of a window-sized background layer that lies under `r`, at opacity `alpha`.
    /// When recording (GPU path) the layer is kept once and the copy becomes one textured quad.
    pub fn blit_layer(&mut self, r: Px, l: &super::BgLayer, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if self.recording {
            let (x0, y0) = (r.x.max(0), r.y.max(0));
            let (x1, y1) = ((r.x + r.w).max(0).min(self.w as i32).min(l.w as i32), (r.y + r.h).max(0).min(self.h as i32).min(l.h as i32));
            if x1 <= x0 || y1 <= y0 || l.rgb.len() < l.w * l.h * 3 {
                return;
            }
            if !self.layers.iter().any(|k| k.0 == l.id) {
                if self.layers.len() >= 8 {
                    self.layers.remove(0);
                }
                self.layers.push((l.id, l.w, l.h, l.rgb.clone()));
            }
            self.cmds.push(DrawCmd::Image { id: l.id, x: x0, y: y0, w: x1 - x0, h: y1 - y0, alpha });
            return;
        }
        self.blit_layer_off(r, l, alpha, 0, 0);
    }

    /// Like [`Frame::blit_layer`] for a frame whose pixel `(x, y)` is the layer pixel `(x + dx, y + dy)` (a pane drawn in its own local frame).
    pub fn blit_layer_off(&mut self, r: Px, l: &super::BgLayer, alpha: u8, dx: i32, dy: i32) {
        if alpha == 0 || self.recording {
            return;
        }
        let x0 = r.x.max(0).max(-dx) as usize;
        let y0 = r.y.max(0).max(-dy) as usize;
        let x1 = ((r.x + r.w).max(0) as usize).min(self.w).min((l.w as i32 - dx).max(0) as usize);
        let y1 = ((r.y + r.h).max(0) as usize).min(self.h).min((l.h as i32 - dy).max(0) as usize);
        let a = alpha as u32;
        for y in y0..y1.max(y0) {
            for x in x0..x1.max(x0) {
                let o = ((y as i32 + dy) as usize * l.w + (x as i32 + dx) as usize) * 3;
                let (sr, sg, sb) = (l.rgb[o] as u32 * a / 255, l.rgb[o + 1] as u32 * a / 255, l.rgb[o + 2] as u32 * a / 255);
                let p = &mut self.pix[y * self.w + x];
                *p = if a == 255 { pack(255, sr, sg, sb) } else { over(*p, a, sr, sg, sb) };
            }
        }
    }

    pub fn outline(&mut self, r: Px, c: TRgb, alpha: u8) {
        self.fill(Px::new(r.x, r.y, r.w, 1), c, alpha);
        self.fill(Px::new(r.x, r.y + r.h - 1, r.w, 1), c, alpha);
        self.fill(Px::new(r.x, r.y, 1, r.h), c, alpha);
        self.fill(Px::new(r.x + r.w - 1, r.y, 1, r.h), c, alpha);
    }

    /// Blend a coverage bitmap tinted with `c`, clipped to `clip`.
    #[allow(clippy::too_many_arguments)]
    pub fn blit(&mut self, x: i32, y: i32, w: usize, h: usize, cov: &[u8], c: TRgb, clip: Px) {
        if self.recording {
            let (x0, y0) = (x.max(clip.x).max(0), y.max(clip.y).max(0));
            let (x1, y1) = ((x + w as i32).min(clip.x + clip.w).min(self.w as i32), (y + h as i32).min(clip.y + clip.h).min(self.h as i32));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            let key = (self.generation, cov.as_ptr() as usize, w, h);
            if self.known.insert(key) {
                self.new_glyphs.push((key, cov.to_vec()));
            }
            self.cmds.push(DrawCmd::Glyph { key, x: x0, y: y0, sx: x0 - x, sy: y0 - y, w: x1 - x0, h: y1 - y0, rgb: [c.0, c.1, c.2] });
            return;
        }
        for gy in 0..h {
            let py = y + gy as i32;
            if py < clip.y || py >= clip.y + clip.h || py < 0 || py as usize >= self.h {
                continue;
            }
            for gx in 0..w {
                let px = x + gx as i32;
                if px < clip.x || px >= clip.x + clip.w || px < 0 || px as usize >= self.w {
                    continue;
                }
                let a = cov[gy * w + gx] as u32;
                if a == 0 {
                    continue;
                }
                let i = py as usize * self.w + px as usize;
                self.pix[i] = over(self.pix[i], a, c.0 as u32 * a / 255, c.1 as u32 * a / 255, c.2 as u32 * a / 255);
            }
        }
    }

    /// Colour bitmap (RGBA, alpha not premultiplied). Recorded for the GPU colour atlas; without usable RGBA data the `mask` silhouette is drawn instead.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_color(&mut self, x: i32, y: i32, w: usize, h: usize, rgba: &[u8], mask: &[u8], fg: TRgb, clip: Px) {
        if self.recording {
            if rgba.len() < w * h * 4 || w == 0 || h == 0 {
                self.blit(x, y, w, h, mask, fg, clip);
                return;
            }
            let (x0, y0) = (x.max(clip.x).max(0), y.max(clip.y).max(0));
            let (x1, y1) = ((x + w as i32).min(clip.x + clip.w).min(self.w as i32), (y + h as i32).min(clip.y + clip.h).min(self.h as i32));
            if x1 <= x0 || y1 <= y0 {
                return;
            }
            // Content hash, not the pointer: emoji clusters are cloned per use, so addresses are reused.
            let key = (self.generation, colour_hash(&rgba[..w * h * 4]), w, h);
            if self.known.insert(key) {
                self.new_colour.push((key, rgba[..w * h * 4].to_vec()));
            }
            self.cmds.push(DrawCmd::ColorGlyph { key, x: x0, y: y0, sx: x0 - x, sy: y0 - y, w: x1 - x0, h: y1 - y0 });
            return;
        }
        for gy in 0..h {
            let py = y + gy as i32;
            if py < clip.y || py >= clip.y + clip.h || py < 0 || py as usize >= self.h {
                continue;
            }
            for gx in 0..w {
                let px = x + gx as i32;
                if px < clip.x || px >= clip.x + clip.w || px < 0 || px as usize >= self.w {
                    continue;
                }
                let p = &rgba[(gy * w + gx) * 4..][..4];
                let a = p[3] as u32;
                if a == 0 {
                    continue;
                }
                let i = py as usize * self.w + px as usize;
                self.pix[i] = over(self.pix[i], a, p[0] as u32 * a / 255, p[1] as u32 * a / 255, p[2] as u32 * a / 255);
            }
        }
    }

    /// VT100 double-width or double-height lines: the line `y..y+ch`, already drawn at normal size over `sw` pixels wide starting at `x`,
    /// is stretched by two in width (and, for double height, by two in height: `half` 0 = top half, 1 = bottom half).
    /// No effect for recorded GPU rendering (those lines stay at normal size).
    pub fn stretch_row(&mut self, x: i32, y: i32, sw: i32, ch: i32, dw: i32, half: Option<i32>) {
        if self.recording || sw <= 0 || ch <= 0 || x < 0 || y < 0 {
            return;
        }
        let (x, y, sw, ch) = (x as usize, y as usize, sw as usize, ch as usize);
        if y + ch > self.h || x + sw > self.w {
            return;
        }
        let dw = (dw.max(0) as usize).min(self.w - x);
        let mut src = vec![0u32; sw * ch];
        for r in 0..ch {
            src[r * sw..(r + 1) * sw].copy_from_slice(&self.pix[(y + r) * self.w + x..(y + r) * self.w + x + sw]);
        }
        for r in 0..ch {
            let sr = match half {
                None => r,
                Some(h) => ((h as usize * ch + r) / 2).min(ch - 1),
            };
            for c in 0..dw {
                self.pix[(y + r) * self.w + x + c] = src[sr * sw + (c / 2).min(sw - 1)];
            }
        }
    }

    pub fn dim(&mut self, r: Px, c: TRgb, alpha: u8) {
        self.fill(r, c, alpha);
    }

    /// Bitmaps the GPU atlas has not seen yet. A generation change drops the known set.
    #[cfg(feature = "gpu")]
    pub fn take_new_glyphs(&mut self) -> Vec<(GlyphKey, Vec<u8>)> {
        std::mem::take(&mut self.new_glyphs)
    }

    /// Colour bitmaps the GPU colour atlas has not seen yet.
    #[cfg(feature = "gpu")]
    pub fn take_new_colour_glyphs(&mut self) -> Vec<(GlyphKey, Vec<u8>)> {
        std::mem::take(&mut self.new_colour)
    }

    /// The recorded background layer `id` as (width, height, RGB).
    #[cfg(any(test, feature = "gpu"))]
    pub fn layer_data(&self, id: u64) -> Option<(usize, usize, &[u8])> {
        self.layers.iter().find(|k| k.0 == id).map(|k| (k.1, k.2, k.3.as_slice()))
    }

    /// Keep only the announced bitmaps of generation `g` (older ones are gone from the cache).
    #[cfg(feature = "gpu")]
    pub fn retain_generation(&mut self, g: u64) {
        self.known.retain(|k| k.0 == g);
    }

    /// Forget which bitmaps were announced (after the atlas was reset).
    #[cfg(feature = "gpu")]
    pub fn forget_glyphs(&mut self) {
        self.known.clear();
    }

    /// Binary PPM (for tests and screenshots).
    #[cfg(test)]
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for p in &self.pix {
            let a = (p >> 24).max(1);
            // un-premultiply over black for the preview
            let _ = a;
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        out
    }
}

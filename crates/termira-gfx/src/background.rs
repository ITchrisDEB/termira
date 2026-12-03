//! Background images: decoding (PNG or baseline JPEG) and one-time composition for a window size.
//!
//! The result is an opaque RGB buffer the size of the window: the image laid out as requested,
//! blended with the theme background (`opacity`) and veiled with it again (`tint`) so that text
//! stays readable. The renderer only has to copy rows of it under the cells.

use crate::image::{GfxError, Image};
use crate::{jpeg, png};

/// How the image is placed in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Original size, centred.
    Center,
    /// Scaled to fit entirely inside, aspect ratio kept, centred.
    Fit,
    /// Scaled to cover the whole window, aspect ratio kept, cropped.
    Fill,
    /// Original size, repeated.
    Tile,
}

/// Decodes a PNG or baseline JPEG file (detected from its content, not its name).
pub fn decode(data: &[u8]) -> Result<Image, GfxError> {
    if png::is_png(data) {
        png::decode(data, &png::PngLimits::default())
    } else if jpeg::is_jpeg(data) {
        jpeg::decode(data, &jpeg::JpegLimits::default())
    } else {
        Err(GfxError::Unsupported("background image must be a PNG or a baseline JPEG"))
    }
}

/// Resizes to `nw` x `nh`: area average when shrinking, bilinear when enlarging.
pub fn resize(img: &Image, nw: u32, nh: u32) -> Image {
    let (sw, sh) = (img.width as usize, img.height as usize);
    let (nw, nh) = (nw.max(1) as usize, nh.max(1) as usize);
    let mut out = vec![0u8; nw * nh * 4];
    let px = |x: usize, y: usize, c: usize| img.rgba[(y * sw + x) * 4 + c] as f32;
    for y in 0..nh {
        let (y0, y1) = (y as f32 * sh as f32 / nh as f32, (y + 1) as f32 * sh as f32 / nh as f32);
        for x in 0..nw {
            let (x0, x1) = (x as f32 * sw as f32 / nw as f32, (x + 1) as f32 * sw as f32 / nw as f32);
            let o = (y * nw + x) * 4;
            if x1 - x0 > 1.0 || y1 - y0 > 1.0 {
                let (ix0, ix1) = (x0 as usize, (x1.ceil() as usize).min(sw).max(x0 as usize + 1));
                let (iy0, iy1) = (y0 as usize, (y1.ceil() as usize).min(sh).max(y0 as usize + 1));
                let n = ((ix1 - ix0) * (iy1 - iy0)) as f32;
                for c in 0..4 {
                    let mut s = 0.0;
                    for yy in iy0..iy1 {
                        for xx in ix0..ix1 {
                            s += px(xx, yy, c);
                        }
                    }
                    out[o + c] = (s / n).round() as u8;
                }
            } else {
                let (fx, fy) = (((x0 + x1) / 2.0 - 0.5).max(0.0), ((y0 + y1) / 2.0 - 0.5).max(0.0));
                let (ax, ay) = (fx as usize, fy as usize);
                let (bx, by) = ((ax + 1).min(sw - 1), (ay + 1).min(sh - 1));
                let (tx, ty) = (fx - ax as f32, fy - ay as f32);
                for c in 0..4 {
                    let top = px(ax, ay, c) * (1.0 - tx) + px(bx, ay, c) * tx;
                    let bot = px(ax, by, c) * (1.0 - tx) + px(bx, by, c) * tx;
                    out[o + c] = (top * (1.0 - ty) + bot * ty).round() as u8;
                }
            }
        }
    }
    Image { width: nw as u32, height: nh as u32, rgba: out }
}

/// Composes the background for a `w` x `h` window. Returns `w * h * 3` RGB bytes.
///
/// `opacity` (0..=1) is the weight of the image against `bg`; `tint` (0..=1) is how much of `bg`
/// is laid over the result afterwards. Both are clamped.
pub fn compose(img: &Image, layout: Layout, w: usize, h: usize, bg: [u8; 3], opacity: f32, tint: f32) -> Vec<u8> {
    let (op, tint) = (opacity.clamp(0.0, 1.0), tint.clamp(0.0, 1.0));
    let mut out = vec![0u8; w * h * 3];
    if w == 0 || h == 0 {
        return out;
    }
    for p in out.chunks_exact_mut(3) {
        p.copy_from_slice(&bg);
    }
    let (iw, ih) = (img.width as usize, img.height as usize);
    let scaled;
    let src: &Image = match layout {
        Layout::Center | Layout::Tile => img,
        Layout::Fit => {
            let k = (w as f64 / iw as f64).min(h as f64 / ih as f64);
            let nw = ((iw as f64 * k).round() as usize).clamp(1, w);
            let nh = ((ih as f64 * k).round() as usize).clamp(1, h);
            scaled = if (nw, nh) == (iw, ih) { img.clone() } else { resize(img, nw as u32, nh as u32) };
            &scaled
        }
        Layout::Fill => {
            // Crop the source to the window's aspect ratio, then scale to exactly the window:
            // memory never exceeds w * h, whatever the source proportions.
            let (cw, ch) = if w as u64 * ih as u64 > h as u64 * iw as u64 {
                (iw, ((h as u64 * iw as u64 / w as u64) as usize).clamp(1, ih))
            } else {
                (((w as u64 * ih as u64 / h as u64) as usize).clamp(1, iw), ih)
            };
            let (x0, y0) = ((iw - cw) / 2, (ih - ch) / 2);
            let mut crop = Vec::with_capacity(cw * ch * 4);
            for y in y0..y0 + ch {
                crop.extend_from_slice(&img.rgba[(y * iw + x0) * 4..(y * iw + x0 + cw) * 4]);
            }
            let crop = Image { width: cw as u32, height: ch as u32, rgba: crop };
            scaled = if (cw, ch) == (w, h) { crop } else { resize(&crop, w as u32, h as u32) };
            &scaled
        }
    };
    let (sw, sh) = (src.width as i64, src.height as i64);
    let (ox, oy) = ((w as i64 - sw) / 2, (h as i64 - sh) / 2);
    for y in 0..h {
        for x in 0..w {
            let (ix, iy) = if layout == Layout::Tile {
                ((x as i64).rem_euclid(sw), (y as i64).rem_euclid(sh))
            } else {
                (x as i64 - ox, y as i64 - oy)
            };
            if ix < 0 || iy < 0 || ix >= sw || iy >= sh {
                continue;
            }
            let i = (iy as usize * sw as usize + ix as usize) * 4;
            let a = src.rgba[i + 3] as f32 / 255.0 * op;
            let o = (y * w + x) * 3;
            for c in 0..3 {
                let v = bg[c] as f32 + (src.rgba[i + c] as f32 - bg[c] as f32) * a;
                out[o + c] = (v + (bg[c] as f32 - v) * tint).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: c.iter().copied().cycle().take((w * h * 4) as usize).collect() }
    }

    fn at(buf: &[u8], w: usize, x: usize, y: usize) -> [u8; 3] {
        let o = (y * w + x) * 3;
        [buf[o], buf[o + 1], buf[o + 2]]
    }

    #[test]
    fn fill_couvre_tout_et_fit_laisse_des_bandes() {
        let img = solid(4, 2, [200, 0, 0, 255]);
        let bg = [0, 0, 50];
        let fill = compose(&img, Layout::Fill, 8, 8, bg, 1.0, 0.0);
        assert!((0..8).all(|y| (0..8).all(|x| at(&fill, 8, x, y) == [200, 0, 0])));
        let fit = compose(&img, Layout::Fit, 8, 8, bg, 1.0, 0.0);
        assert_eq!(at(&fit, 8, 4, 4), [200, 0, 0]);
        assert_eq!(at(&fit, 8, 4, 0), bg);
    }

    #[test]
    fn proportions_extremes_ne_font_pas_la_memoire() {
        let img = solid(1, 10_000, [9, 9, 9, 255]);
        let o = compose(&img, Layout::Fill, 2000, 1000, [0, 0, 0], 1.0, 0.0);
        assert_eq!(o.len(), 2000 * 1000 * 3);
        assert_eq!(at(&o, 2000, 1999, 999), [9; 3]);
        let o = compose(&img, Layout::Fit, 2000, 1000, [0, 0, 0], 1.0, 0.0);
        assert_eq!(o.len(), 2000 * 1000 * 3);
    }

    #[test]
    fn center_et_tile() {
        let img = solid(2, 2, [255, 255, 255, 255]);
        let c = compose(&img, Layout::Center, 6, 6, [0, 0, 0], 1.0, 0.0);
        assert_eq!(at(&c, 6, 3, 3), [255; 3]);
        assert_eq!(at(&c, 6, 0, 0), [0; 3]);
        let t = compose(&img, Layout::Tile, 6, 6, [0, 0, 0], 1.0, 0.0);
        assert_eq!(at(&t, 6, 0, 0), [255; 3]);
        assert_eq!(at(&t, 6, 5, 5), [255; 3]);
    }

    #[test]
    fn opacite_et_teinte_melangent_avec_le_fond() {
        let img = solid(1, 1, [200, 200, 200, 255]);
        let half = compose(&img, Layout::Fill, 2, 2, [0, 0, 0], 0.5, 0.0);
        assert_eq!(at(&half, 2, 0, 0), [100; 3]);
        let tinted = compose(&img, Layout::Fill, 2, 2, [0, 0, 0], 1.0, 0.75);
        assert_eq!(at(&tinted, 2, 1, 1), [50; 3]);
        let none = compose(&img, Layout::Fill, 2, 2, [9, 9, 9], 0.0, 0.0);
        assert_eq!(at(&none, 2, 1, 1), [9; 3]);
    }

    #[test]
    fn alpha_de_l_image_laisse_voir_le_fond() {
        let img = solid(1, 1, [200, 200, 200, 0]);
        let o = compose(&img, Layout::Fill, 2, 2, [7, 7, 7], 1.0, 0.0);
        assert_eq!(at(&o, 2, 0, 0), [7; 3]);
    }

    #[test]
    fn resize_moyenne_en_reduction() {
        let mut img = solid(2, 1, [0, 0, 0, 255]);
        img.rgba[4..7].copy_from_slice(&[100, 100, 100]);
        assert_eq!(resize(&img, 1, 1).rgba, vec![50, 50, 50, 255]);
        assert_eq!(resize(&solid(1, 1, [9, 8, 7, 255]), 3, 3).rgba[..4], [9, 8, 7, 255]);
    }

    #[test]
    fn format_inconnu_refuse() {
        assert!(matches!(decode(b"GIF89a"), Err(GfxError::Unsupported(_))));
    }
}

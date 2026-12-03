//! Drawing of terminal images (Kitty graphics protocol, Sixel, iTerm2) on top of the text.
//!
//! Each placement occupies `cols × rows` cells; the source region of the image is scaled into it
//! (nearest neighbour) with alpha blending. Only the software renderer draws images: the GPU engine
//! (recorded commands) ignores them for now.

use termira_gfx::graphics::RenderItem;

use super::{Frame, Px};

#[inline]
fn over(dst: u32, a: u32, r: u32, g: u32, b: u32) -> u32 {
    let inv = 255 - a;
    let ch = |d: u32, s: u32| (s + (d * inv + 127) / 255).min(255);
    ch(dst >> 24, a) << 24 | ch(dst >> 16 & 255, r) << 16 | ch(dst >> 8 & 255, g) << 8 | ch(dst & 255, b)
}

/// Draws `items` into the area `area` (padding already removed), `top_row` being the absolute line at the top of the view.
pub fn draw_images(f: &mut Frame, area: Px, cw: i32, ch: i32, items: &[RenderItem], top_row: i64) {
    if f.recording {
        return;
    }
    for it in items {
        let dx = area.x + it.col as i32 * cw + it.x_off as i32;
        let dy = area.y + (it.row - top_row) as i32 * ch + it.y_off as i32;
        let dw = if it.dst.0 > 0 { it.dst.0 as i32 } else { (it.cols as i32 * cw - it.x_off as i32).max(1) };
        let dh = if it.dst.1 > 0 { it.dst.1 as i32 } else { (it.rows as i32 * ch - it.y_off as i32).max(1) };
        let (sx, sy, sw, sh) = it.src;
        if sw == 0 || sh == 0 || it.img_w == 0 || it.rgba.len() < (it.img_w * it.img_h * 4) as usize {
            continue;
        }
        for py in 0..dh {
            let y = dy + py;
            if y < area.y || y >= area.y + area.h || y < 0 || y as usize >= f.h {
                continue;
            }
            let src_y = (sy + (py as u64 * sh as u64 / dh as u64) as u32).min(it.img_h - 1);
            for px in 0..dw {
                let x = dx + px;
                if x < area.x || x >= area.x + area.w || x < 0 || x as usize >= f.w {
                    continue;
                }
                let src_x = (sx + (px as u64 * sw as u64 / dw as u64) as u32).min(it.img_w - 1);
                let i = ((src_y * it.img_w + src_x) * 4) as usize;
                let a = it.rgba[i + 3] as u32;
                if a == 0 {
                    continue;
                }
                let (r, g, b) = (it.rgba[i] as u32 * a / 255, it.rgba[i + 1] as u32 * a / 255, it.rgba[i + 2] as u32 * a / 255);
                let o = y as usize * f.w + x as usize;
                f.pix[o] = if a == 255 { 0xff00_0000 | r << 16 | g << 8 | b } else { over(f.pix[o], a, r, g, b) };
            }
        }
    }
}

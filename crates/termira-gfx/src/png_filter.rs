//! PNG: scanline filters and Adam7 passes.

use crate::image::GfxError;

/// Geometry of an image pass: origin, step, and sub-image dimensions.
#[derive(Debug, Clone, Copy)]
pub struct Pass {
    pub x0: u32,
    pub y0: u32,
    pub dx: u32,
    pub dy: u32,
    pub w: u32,
    pub h: u32,
}

const ADAM7: [(u32, u32, u32, u32); 7] = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// Passes to decode (a single one for a non-interlaced image). Empty passes are omitted.
pub fn passes(width: u32, height: u32, interlaced: bool) -> Vec<Pass> {
    let list: &[(u32, u32, u32, u32)] = if interlaced { &ADAM7 } else { &[(0, 0, 1, 1)] };
    list.iter()
        .map(|&(x0, y0, dx, dy)| Pass {
            x0,
            y0,
            dx,
            dy,
            w: if width > x0 { (width - x0).div_ceil(dx) } else { 0 },
            h: if height > y0 { (height - y0).div_ceil(dy) } else { 0 },
        })
        .filter(|p| p.w > 0 && p.h > 0)
        .collect()
}

/// Bytes per row (excluding the filter byte) for a given width and bits per pixel.
pub fn stride(width: u32, bits_per_pixel: u32) -> usize {
    (width as usize * bits_per_pixel as usize).div_ceil(8)
}

/// Raw size (including filter bytes) expected for the whole image.
pub fn raw_size(width: u32, height: u32, bits_per_pixel: u32, interlaced: bool) -> usize {
    passes(width, height, interlaced)
        .iter()
        .map(|p| (stride(p.w, bits_per_pixel) + 1).saturating_mul(p.h as usize))
        .fold(0usize, |a, b| a.saturating_add(b))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (a as i32, b as i32, c as i32);
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Removes the filters from `h` rows of `stride` bytes (each preceded by a filter byte) read from
/// `raw`, and returns the raw rows concatenated.
pub fn unfilter(raw: &[u8], stride: usize, h: usize, bpp: usize) -> Result<Vec<u8>, GfxError> {
    if raw.len() < (stride + 1) * h {
        return Err(GfxError::Truncated);
    }
    let mut out = vec![0u8; stride * h];
    for y in 0..h {
        let line = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let ft = line[0];
        let src = &line[1..];
        let (before, cur) = out.split_at_mut(y * stride);
        let cur = &mut cur[..stride];
        let prev: &[u8] = if y > 0 { &before[(y - 1) * stride..] } else { &[] };
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let b = if y > 0 { prev[i] } else { 0 };
            let c = if y > 0 && i >= bpp { prev[i - bpp] } else { 0 };
            cur[i] = src[i].wrapping_add(match ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err(GfxError::Invalid("unknown PNG filter type")),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_adam7_couvrent_l_image() {
        for (w, h) in [(1, 1), (3, 5), (8, 8), (9, 17), (2, 1)] {
            let total: u32 = passes(w, h, true).iter().map(|p| p.w * p.h).sum();
            assert_eq!(total, w * h, "{w}x{h}");
        }
        assert_eq!(passes(5, 5, false).len(), 1);
    }

    #[test]
    fn filtres() {
        // 2 rows of 3 bytes: Sub then Up
        let raw = [1, 1, 1, 1, 2, 1, 1, 1];
        assert_eq!(unfilter(&raw, 3, 2, 1).unwrap(), [1, 2, 3, 2, 3, 4]);
        assert!(unfilter(&[9, 0], 1, 1, 1).is_err());
        assert!(unfilter(&[0], 1, 1, 1).is_err());
    }
}

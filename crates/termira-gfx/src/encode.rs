//! Minimal encoders (zlib “stored” and PNG) used to generate test fixtures in pure Rust.
//! They optimize nothing: they produce valid files, with every filter and Adam7.

use crate::checksum::{adler32, crc32};
use crate::png_filter::{passes, stride};

/// Wraps `data` in a zlib stream made of stored DEFLATE blocks.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(c) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        out.extend_from_slice(&(c.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        out.extend_from_slice(c);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Description of a PNG to produce. `rows` contains the **non-interlaced** rows, pixels
/// packed at `depth` bits, `stride` bytes per row.
pub struct PngSpec<'a> {
    pub width: u32,
    pub height: u32,
    pub color: u8,
    pub depth: u8,
    pub interlaced: bool,
    pub palette: &'a [[u8; 3]],
    pub trns: &'a [u8],
    /// If `Some(t)`, every scanline uses filter `t`; otherwise rotation through 0..=4.
    pub filter: Option<u8>,
    pub rows: &'a [u8],
}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(body);
    out.extend_from_slice(&crc32(&[ty, body]).to_be_bytes());
}

fn get_px(row: &[u8], x: usize, bits: usize) -> u64 {
    if bits >= 8 {
        let b = bits / 8;
        row[x * b..(x + 1) * b].iter().fold(0u64, |a, &v| (a << 8) | v as u64)
    } else {
        let bit = x * bits;
        ((row[bit / 8] >> (8 - bits - bit % 8)) & ((1u8 << bits) - 1)) as u64
    }
}

fn put_px(row: &mut [u8], x: usize, bits: usize, v: u64) {
    if bits >= 8 {
        let b = bits / 8;
        for i in 0..b {
            row[x * b + i] = (v >> (8 * (b - 1 - i))) as u8;
        }
    } else {
        let bit = x * bits;
        row[bit / 8] |= (v as u8) << (8 - bits - bit % 8);
    }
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

fn filter_rows(rows: &[u8], st: usize, h: usize, bpp: usize, filter: Option<u8>, out: &mut Vec<u8>) {
    for y in 0..h {
        let ft = filter.unwrap_or((y % 5) as u8);
        out.push(ft);
        for i in 0..st {
            let cur = rows[y * st + i];
            let a = if i >= bpp { rows[y * st + i - bpp] } else { 0 };
            let b = if y > 0 { rows[(y - 1) * st + i] } else { 0 };
            let c = if y > 0 && i >= bpp { rows[(y - 1) * st + i - bpp] } else { 0 };
            out.push(cur.wrapping_sub(match ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                _ => paeth(a, b, c),
            }));
        }
    }
}

/// Produces a valid PNG file from `spec`.
pub fn encode_png(spec: &PngSpec) -> Vec<u8> {
    let channels = match spec.color {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        _ => 4,
    };
    let bits = channels * spec.depth as usize;
    let full_stride = stride(spec.width, bits as u32);
    let bpp = bits.div_ceil(8).max(1);
    let mut raw = Vec::new();
    for p in passes(spec.width, spec.height, spec.interlaced) {
        let st = stride(p.w, bits as u32);
        let mut sub = vec![0u8; st * p.h as usize];
        for ry in 0..p.h as usize {
            let src_y = p.y0 as usize + ry * p.dy as usize;
            let src = &spec.rows[src_y * full_stride..(src_y + 1) * full_stride];
            for rx in 0..p.w as usize {
                let sx = p.x0 as usize + rx * p.dx as usize;
                let v = get_px(src, sx, bits);
                put_px(&mut sub[ry * st..(ry + 1) * st], rx, bits, v);
            }
        }
        filter_rows(&sub, st, p.h as usize, bpp, spec.filter, &mut raw);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&spec.width.to_be_bytes());
    ihdr.extend_from_slice(&spec.height.to_be_bytes());
    ihdr.extend_from_slice(&[spec.depth, spec.color, 0, 0, u8::from(spec.interlaced)]);
    chunk(&mut out, b"IHDR", &ihdr);
    if !spec.palette.is_empty() {
        let pl: Vec<u8> = spec.palette.iter().flatten().copied().collect();
        chunk(&mut out, b"PLTE", &pl);
    }
    if !spec.trns.is_empty() {
        chunk(&mut out, b"tRNS", spec.trns);
    }
    let z = zlib_stored(&raw);
    // Two IDATs to exercise concatenation.
    let mid = z.len() / 2;
    chunk(&mut out, b"IDAT", &z[..mid]);
    chunk(&mut out, b"IDAT", &z[mid..]);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// 8-bit RGBA PNG from RGBA pixels, non-interlaced, alternating filters.
pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    encode_png(&PngSpec { width, height, color: 6, depth: 8, interlaced: false, palette: &[], trns: &[], filter: None, rows: rgba })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inflate::zlib_decompress;

    #[test]
    fn zlib_stocke_aller_retour() {
        for n in [0usize, 1, 100, 65535, 65536, 200_000] {
            let d: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
            assert_eq!(zlib_decompress(&zlib_stored(&d), usize::MAX).unwrap(), d);
        }
    }
}

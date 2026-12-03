//! Complete PNG decoder: every color type and bit depth, palette, transparency
//! (`tRNS`), Adam7 interlacing, CRC checks of critical chunks. RGBA8 output.

use crate::checksum::crc32;
use crate::image::{GfxError, Image};
use crate::inflate::zlib_decompress;
use crate::png_filter::{passes, raw_size, stride, unfilter};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Decoding limits.
#[derive(Debug, Clone, Copy)]
pub struct PngLimits {
    /// Maximum number of pixels (width × height).
    pub max_pixels: u64,
    /// Maximum size of one side.
    pub max_side: u32,
}

impl Default for PngLimits {
    fn default() -> Self {
        PngLimits { max_pixels: 100_000_000, max_side: 20_000 }
    }
}

/// Reports whether `data` starts with the PNG signature.
pub fn is_png(data: &[u8]) -> bool {
    data.starts_with(&SIGNATURE)
}

struct Header {
    w: u32,
    h: u32,
    depth: u8,
    color: u8,
    interlaced: bool,
}

impl Header {
    fn channels(&self) -> u32 {
        match self.color {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }
    fn bits_per_pixel(&self) -> u32 {
        self.channels() * self.depth as u32
    }
}

fn parse_header(d: &[u8], lim: &PngLimits) -> Result<Header, GfxError> {
    if d.len() != 13 {
        return Err(GfxError::Invalid("incorrect IHDR size"));
    }
    let h = Header {
        w: u32::from_be_bytes([d[0], d[1], d[2], d[3]]),
        h: u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
        depth: d[8],
        color: d[9],
        interlaced: match d[12] {
            0 => false,
            1 => true,
            _ => return Err(GfxError::Invalid("unknown interlace method")),
        },
    };
    if d[10] != 0 || d[11] != 0 {
        return Err(GfxError::Invalid("unknown compression or filter method"));
    }
    let ok = match h.color {
        0 => matches!(h.depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(h.depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(h.depth, 8 | 16),
        _ => false,
    };
    if !ok {
        return Err(GfxError::Invalid("illegal color type / bit depth combination"));
    }
    if h.w == 0 || h.h == 0 {
        return Err(GfxError::Invalid("zero dimensions"));
    }
    if h.w > lim.max_side || h.h > lim.max_side || (h.w as u64) * (h.h as u64) > lim.max_pixels {
        return Err(GfxError::TooLarge);
    }
    Ok(h)
}

/// Sample `i` (in units of `depth` bits) of row `row`.
fn sample(row: &[u8], i: usize, depth: u8) -> u16 {
    match depth {
        8 => row[i] as u16,
        16 => u16::from_be_bytes([row[2 * i], row[2 * i + 1]]),
        d => {
            let per = 8 / d as usize;
            let shift = 8 - d as usize * (i % per + 1);
            ((row[i / per] >> shift) & ((1u8 << d) - 1)) as u16
        }
    }
}

struct Transform<'a> {
    palette: &'a [[u8; 3]],
    palette_alpha: &'a [u8],
    /// Transparent color (gray or RGB, raw values of `depth` bits).
    key: Option<[u16; 3]>,
}

fn to8(v: u16, depth: u8) -> u8 {
    match depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        d => (v as u32 * 255 / ((1u32 << d) - 1)) as u8,
    }
}

fn convert_pixel(h: &Header, row: &[u8], x: usize, t: &Transform) -> [u8; 4] {
    let d = h.depth;
    match h.color {
        0 => {
            let v = sample(row, x, d);
            let g = to8(v, d);
            let a = if t.key.is_some_and(|k| k[0] == v) { 0 } else { 255 };
            [g, g, g, a]
        }
        2 => {
            let s = [sample(row, 3 * x, d), sample(row, 3 * x + 1, d), sample(row, 3 * x + 2, d)];
            let a = if t.key == Some(s) { 0 } else { 255 };
            [to8(s[0], d), to8(s[1], d), to8(s[2], d), a]
        }
        3 => {
            let i = sample(row, x, d) as usize;
            let c = t.palette.get(i).copied().unwrap_or([0, 0, 0]);
            [c[0], c[1], c[2], t.palette_alpha.get(i).copied().unwrap_or(255)]
        }
        4 => {
            let g = to8(sample(row, 2 * x, d), d);
            [g, g, g, to8(sample(row, 2 * x + 1, d), d)]
        }
        _ => [
            to8(sample(row, 4 * x, d), d),
            to8(sample(row, 4 * x + 1, d), d),
            to8(sample(row, 4 * x + 2, d), d),
            to8(sample(row, 4 * x + 3, d), d),
        ],
    }
}

/// Decodes a complete PNG to RGBA8.
pub fn decode(data: &[u8], lim: &PngLimits) -> Result<Image, GfxError> {
    if !is_png(data) {
        return Err(GfxError::Invalid("missing PNG signature"));
    }
    let mut pos = 8;
    let mut hdr: Option<Header> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut seen_end = false;
    while pos + 12 <= data.len() {
        let len = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        if len > 0x7FFF_FFFF || pos + 12 + len > data.len() {
            return Err(GfxError::Truncated);
        }
        let ty = &data[pos + 4..pos + 8];
        let body = &data[pos + 8..pos + 8 + len];
        let crc = u32::from_be_bytes([data[pos + 8 + len], data[pos + 9 + len], data[pos + 10 + len], data[pos + 11 + len]]);
        let critical = ty[0] & 0x20 == 0;
        if critical && crc32(&[ty, body]) != crc {
            return Err(GfxError::Invalid("incorrect PNG chunk CRC"));
        }
        pos += 12 + len;
        match ty {
            b"IHDR" if hdr.is_none() => hdr = Some(parse_header(body, lim)?),
            b"IHDR" => return Err(GfxError::Invalid("duplicate IHDR")),
            _ if hdr.is_none() => return Err(GfxError::Invalid("IHDR must come first")),
            b"PLTE" => {
                if body.len() % 3 > 0 || body.len() > 768 {
                    return Err(GfxError::Invalid("invalid palette"));
                }
                palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => {
                if idat.len().saturating_add(len) > 1 << 31 {
                    return Err(GfxError::TooLarge);
                }
                idat.extend_from_slice(body);
            }
            b"IEND" => {
                seen_end = true;
                break;
            }
            _ => {
                if critical {
                    return Err(GfxError::Unsupported("unknown critical PNG chunk"));
                }
            }
        }
    }
    let h = hdr.ok_or(GfxError::Invalid("missing IHDR"))?;
    if !seen_end && idat.is_empty() {
        return Err(GfxError::Truncated);
    }
    if h.color == 3 && palette.is_empty() {
        return Err(GfxError::Invalid("missing palette"));
    }
    finish(&h, &idat, &palette, &trns)
}

fn finish(h: &Header, idat: &[u8], palette: &[[u8; 3]], trns: &[u8]) -> Result<Image, GfxError> {
    let key = match (h.color, trns.len()) {
        (0, n) if n >= 2 => Some([u16::from_be_bytes([trns[0], trns[1]]), 0, 0]),
        (2, n) if n >= 6 => Some([
            u16::from_be_bytes([trns[0], trns[1]]),
            u16::from_be_bytes([trns[2], trns[3]]),
            u16::from_be_bytes([trns[4], trns[5]]),
        ]),
        _ => None,
    };
    let t = Transform { palette, palette_alpha: if h.color == 3 { trns } else { &[] }, key };
    let bpp_bits = h.bits_per_pixel();
    let expected = raw_size(h.w, h.h, bpp_bits, h.interlaced);
    let raw = zlib_decompress(idat, expected)?;
    if raw.len() < expected {
        return Err(GfxError::Truncated);
    }
    let mut img = Image::blank(h.w, h.h, usize::MAX).ok_or(GfxError::TooLarge)?;
    let bpp = (bpp_bits as usize).div_ceil(8).max(1);
    let mut off = 0;
    for p in passes(h.w, h.h, h.interlaced) {
        let st = stride(p.w, bpp_bits);
        let n = (st + 1) * p.h as usize;
        let rows = unfilter(&raw[off..off + n], st, p.h as usize, bpp)?;
        off += n;
        for ry in 0..p.h as usize {
            let row = &rows[ry * st..(ry + 1) * st];
            let y = p.y0 as usize + ry * p.dy as usize;
            for rx in 0..p.w as usize {
                let x = p.x0 as usize + rx * p.dx as usize;
                let i = (y * h.w as usize + x) * 4;
                img.rgba[i..i + 4].copy_from_slice(&convert_pixel(h, row, rx, &t));
            }
        }
    }
    Ok(img)
}

/// Dimensions read from the header without decoding the pixels.
pub fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if !is_png(data) || data.len() < 24 || &data[12..16] != b"IHDR" {
        return None;
    }
    Some((
        u32::from_be_bytes([data[16], data[17], data[18], data[19]]),
        u32::from_be_bytes([data[20], data[21], data[22], data[23]]),
    ))
}

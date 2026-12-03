//! Baseline JPEG decoder (sequential DCT, Huffman, 8 bits): grayscale and YCbCr with any
//! chroma subsampling, restart intervals. Progressive, arithmetic-coded, 12-bit and CMYK
//! files are reported as [`GfxError::Unsupported`]. RGBA8 output.

use crate::image::{GfxError, Image};

/// Decoding limits.
#[derive(Debug, Clone, Copy)]
pub struct JpegLimits {
    /// Maximum number of pixels (width × height).
    pub max_pixels: u64,
    /// Maximum size of one side.
    pub max_side: usize,
}

impl Default for JpegLimits {
    fn default() -> Self {
        JpegLimits { max_pixels: 16_000_000, max_side: 8192 }
    }
}

/// Reports whether `data` starts with the JPEG start-of-image marker.
pub fn is_jpeg(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8, 0xFF])
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42,
    49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct Huff {
    /// Smallest code of each length (1..=16), largest code, index of the first symbol.
    mincode: [i32; 17],
    maxcode: [i32; 18],
    valptr: [i32; 17],
    vals: Vec<u8>,
}

impl Huff {
    fn build(counts: &[u8], vals: &[u8]) -> Huff {
        let mut h = Huff { vals: vals.to_vec(), ..Default::default() };
        let mut code = 0i32;
        let mut k = 0i32;
        for l in 1..=16 {
            h.valptr[l] = k;
            h.mincode[l] = code;
            code += counts[l - 1] as i32;
            k += counts[l - 1] as i32;
            h.maxcode[l] = if counts[l - 1] > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        h.maxcode[17] = i32::MAX;
        h
    }
}

#[derive(Clone, Copy, Default)]
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    td: usize,
    ta: usize,
    pred: i32,
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u32,
    n: u32,
    /// Marker met in the entropy-coded data (stops the refill).
    hit_marker: bool,
}

impl<'a> Bits<'a> {
    fn bit(&mut self) -> Result<i32, GfxError> {
        if self.n == 0 {
            let b = if self.hit_marker || self.pos >= self.d.len() {
                0
            } else {
                let b = self.d[self.pos];
                if b == 0xFF {
                    match self.d.get(self.pos + 1) {
                        Some(0) => {
                            self.pos += 2;
                            0xFF
                        }
                        Some(_) => {
                            self.hit_marker = true;
                            0
                        }
                        None => return Err(GfxError::Truncated),
                    }
                } else {
                    self.pos += 1;
                    b
                }
            };
            if self.hit_marker && self.pos >= self.d.len() {
                return Err(GfxError::Truncated);
            }
            self.acc = b as u32;
            self.n = 8;
        }
        self.n -= 1;
        Ok((self.acc >> self.n & 1) as i32)
    }

    fn receive(&mut self, n: u32) -> Result<i32, GfxError> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bit()?;
        }
        Ok(v)
    }

    fn extend(v: i32, n: u32) -> i32 {
        if n == 0 { 0 } else if v < 1 << (n - 1) { v - (1 << n) + 1 } else { v }
    }

    fn decode(&mut self, h: &Huff) -> Result<u8, GfxError> {
        let mut code = 0i32;
        for l in 1..=16 {
            code = code << 1 | self.bit()?;
            if h.maxcode[l] >= 0 && code <= h.maxcode[l] && code >= h.mincode[l] {
                let i = (h.valptr[l] + code - h.mincode[l]) as usize;
                return h.vals.get(i).copied().ok_or(GfxError::Invalid("bad Huffman code"));
            }
        }
        Err(GfxError::Invalid("bad Huffman code"))
    }

    /// Byte-align and skip a restart marker.
    fn restart(&mut self) {
        self.n = 0;
        self.hit_marker = false;
        while self.pos + 1 < self.d.len() {
            if self.d[self.pos] == 0xFF && (0xD0..=0xD7).contains(&self.d[self.pos + 1]) {
                self.pos += 2;
                return;
            }
            self.pos += 1;
        }
    }
}

fn idct(block: &[i32; 64], out: &mut [u8; 64]) {
    // Separable float IDCT: simple and exact enough for a background image.
    let mut tmp = [0f32; 64];
    let mut cos = [[0f32; 8]; 8];
    for (x, row) in cos.iter_mut().enumerate() {
        for (u, c) in row.iter_mut().enumerate() {
            let a = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
            *c = 0.5 * a * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0;
            for u in 0..8 {
                s += cos[x][u] * block[y * 8 + u] as f32;
            }
            tmp[y * 8 + x] = s;
        }
    }
    for x in 0..8 {
        for y in 0..8 {
            let mut s = 0.0;
            for v in 0..8 {
                s += cos[y][v] * tmp[v * 8 + x];
            }
            out[y * 8 + x] = (s + 128.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn u16be(d: &[u8], i: usize) -> Result<usize, GfxError> {
    match (d.get(i), d.get(i + 1)) {
        (Some(a), Some(b)) => Ok((*a as usize) << 8 | *b as usize),
        _ => Err(GfxError::Truncated),
    }
}

/// Decodes a baseline JPEG to RGBA8.
pub fn decode(data: &[u8], lim: &JpegLimits) -> Result<Image, GfxError> {
    if !is_jpeg(data) {
        return Err(GfxError::Invalid("missing JPEG signature"));
    }
    let mut qt = [[0u16; 64]; 4];
    let mut dc: [Huff; 4] = Default::default();
    let mut ac: [Huff; 4] = Default::default();
    let mut comps: Vec<Comp> = Vec::new();
    let (mut w, mut h) = (0usize, 0usize);
    let mut restart = 0usize;
    let mut adobe_transform: Option<u8> = None;
    let mut pos = 2;
    loop {
        // Find the next marker.
        while pos < data.len() && data[pos] != 0xFF {
            pos += 1;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        let m = *data.get(pos).ok_or(GfxError::Truncated)?;
        pos += 1;
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) || m == 0 {
            continue;
        }
        if m == 0xD9 {
            return Err(GfxError::Invalid("no image data"));
        }
        let len = u16be(data, pos)?;
        if len < 2 || pos + len > data.len() {
            return Err(GfxError::Truncated);
        }
        let seg = &data[pos + 2..pos + len];
        pos += len;
        match m {
            0xC0 | 0xC1 => {
                if seg.len() < 6 {
                    return Err(GfxError::Truncated);
                }
                if seg[0] != 8 {
                    return Err(GfxError::Unsupported("JPEG precision other than 8 bits"));
                }
                h = u16be(seg, 1)?;
                w = u16be(seg, 3)?;
                let n = seg[5] as usize;
                if w == 0 || h == 0 {
                    return Err(GfxError::Invalid("zero dimensions"));
                }
                if (w as u64) * (h as u64) > lim.max_pixels || w > lim.max_side || h > lim.max_side {
                    return Err(GfxError::TooLarge);
                }
                if n != 1 && n != 3 {
                    return Err(GfxError::Unsupported("JPEG with other than 1 or 3 components"));
                }
                if seg.len() < 6 + n * 3 {
                    return Err(GfxError::Truncated);
                }
                comps.clear();
                for i in 0..n {
                    let s = &seg[6 + i * 3..];
                    let (hh, vv) = ((s[1] >> 4) as usize, (s[1] & 15) as usize);
                    if !(1..=4).contains(&hh) || !(1..=4).contains(&vv) || s[2] > 3 {
                        return Err(GfxError::Invalid("bad JPEG component"));
                    }
                    comps.push(Comp { id: s[0], h: hh, v: vv, tq: s[2] as usize, ..Default::default() });
                }
            }
            0xC2 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Err(GfxError::Unsupported("progressive or arithmetic JPEG (baseline only)"));
            }
            0xC4 => {
                let mut s = seg;
                while s.len() >= 17 {
                    let (class, id) = (s[0] >> 4, (s[0] & 15) as usize);
                    let counts = &s[1..17];
                    let total: usize = counts.iter().map(|c| *c as usize).sum();
                    if id > 3 || class > 1 || total > 256 || s.len() < 17 + total {
                        return Err(GfxError::Invalid("bad Huffman table"));
                    }
                    let t = Huff::build(counts, &s[17..17 + total]);
                    if class == 0 { dc[id] = t } else { ac[id] = t }
                    s = &s[17 + total..];
                }
            }
            0xDB => {
                let mut s = seg;
                while !s.is_empty() {
                    let (prec, id) = (s[0] >> 4, (s[0] & 15) as usize);
                    let size = if prec == 0 { 64 } else { 128 };
                    if id > 3 || prec > 1 || s.len() < 1 + size {
                        return Err(GfxError::Invalid("bad quantization table"));
                    }
                    for i in 0..64 {
                        qt[id][ZIGZAG[i]] = if prec == 0 { s[1 + i] as u16 } else { (s[1 + 2 * i] as u16) << 8 | s[2 + 2 * i] as u16 };
                    }
                    s = &s[1 + size..];
                }
            }
            0xDD => restart = u16be(seg, 0)?,
            0xEE if seg.len() >= 12 && seg.starts_with(b"Adobe") => adobe_transform = Some(seg[11]),
            0xDA => {
                if comps.is_empty() {
                    return Err(GfxError::Invalid("scan before frame"));
                }
                let n = *seg.first().ok_or(GfxError::Truncated)? as usize;
                if n != comps.len() || seg.len() < 1 + n * 2 {
                    return Err(GfxError::Unsupported("non-interleaved JPEG scan"));
                }
                for i in 0..n {
                    let (cid, t) = (seg[1 + i * 2], seg[2 + i * 2]);
                    let c = comps.iter_mut().find(|c| c.id == cid).ok_or(GfxError::Invalid("unknown scan component"))?;
                    c.td = (t >> 4) as usize & 3;
                    c.ta = (t & 15) as usize & 3;
                }
                return scan(data, pos, w, h, &mut comps, &qt, &dc, &ac, restart, adobe_transform);
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan(
    data: &[u8], pos: usize, w: usize, h: usize, comps: &mut [Comp], qt: &[[u16; 64]; 4], dc: &[Huff; 4], ac: &[Huff; 4],
    restart: usize, adobe: Option<u8>,
) -> Result<Image, GfxError> {
    let hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
    let vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
    let mcus_x = w.div_ceil(8 * hmax);
    let mcus_y = h.div_ceil(8 * vmax);
    // One plane per component, sized to whole MCUs.
    let mut planes: Vec<(usize, Vec<u8>)> = comps.iter().map(|c| (mcus_x * c.h * 8, vec![0u8; mcus_x * c.h * 8 * mcus_y * c.v * 8])).collect();
    let mut bits = Bits { d: data, pos, acc: 0, n: 0, hit_marker: false };
    let mut count = 0usize;
    let mut blk = [0i32; 64];
    let mut px = [0u8; 64];
    for my in 0..mcus_y {
        for mx in 0..mcus_x {
            if restart > 0 && count > 0 && count % restart == 0 {
                bits.restart();
                for c in comps.iter_mut() {
                    c.pred = 0;
                }
            }
            count += 1;
            for (ci, c) in comps.iter_mut().enumerate() {
                for by in 0..c.v {
                    for bx in 0..c.h {
                        blk.fill(0);
                        let t = bits.decode(&dc[c.td])? as u32;
                        if t > 15 {
                            return Err(GfxError::Invalid("bad DC size"));
                        }
                        let diff = Bits::extend(bits.receive(t)?, t);
                        c.pred = c.pred.wrapping_add(diff);
                        let q = &qt[c.tq];
                        blk[0] = c.pred.wrapping_mul(q[0] as i32);
                        let mut k = 1;
                        while k < 64 {
                            let rs = bits.decode(&ac[c.ta])?;
                            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                            if s == 0 {
                                if r == 15 {
                                    k += 16;
                                    continue;
                                }
                                break;
                            }
                            k += r;
                            if k > 63 {
                                return Err(GfxError::Invalid("bad AC run"));
                            }
                            let z = ZIGZAG[k];
                            blk[z] = Bits::extend(bits.receive(s)?, s).wrapping_mul(q[z] as i32);
                            k += 1;
                        }
                        idct(&blk, &mut px);
                        let (stride, plane) = &mut planes[ci];
                        let (x0, y0) = ((mx * c.h + bx) * 8, (my * c.v + by) * 8);
                        for y in 0..8 {
                            let o = (y0 + y) * *stride + x0;
                            plane[o..o + 8].copy_from_slice(&px[y * 8..y * 8 + 8]);
                        }
                    }
                }
            }
        }
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    let ycc = comps.len() == 3 && adobe != Some(0);
    for y in 0..h {
        for x in 0..w {
            let s = |ci: usize| -> i32 {
                let c = &comps[ci];
                let (stride, plane) = &planes[ci];
                plane[(y * c.v / vmax) * stride + x * c.h / hmax] as i32
            };
            if comps.len() == 1 {
                let g = s(0) as u8;
                rgba.extend_from_slice(&[g, g, g, 255]);
            } else if ycc {
                let (yy, cb, cr) = (s(0) as f32, s(1) as f32 - 128.0, s(2) as f32 - 128.0);
                let cl = |v: f32| v.round().clamp(0.0, 255.0) as u8;
                rgba.extend_from_slice(&[cl(yy + 1.402 * cr), cl(yy - 0.344136 * cb - 0.714136 * cr), cl(yy + 1.772 * cb), 255]);
            } else {
                rgba.extend_from_slice(&[s(0) as u8, s(1) as u8, s(2) as u8, 255]);
            }
        }
    }
    Ok(Image { width: w as u32, height: h as u32, rgba })
}

/// Reads the dimensions from the frame header without decoding.
pub fn dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if !is_jpeg(data) {
        return None;
    }
    let mut pos = 2;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let m = data[pos + 1];
        if m == 0xFF || m == 0 || m == 0xD8 || (0xD0..=0xD7).contains(&m) {
            pos += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        let len = u16be(data, pos + 2).ok()?;
        if matches!(m, 0xC0..=0xC2) {
            return Some((u16be(data, pos + 7).ok()? as u32, u16be(data, pos + 5).ok()? as u32));
        }
        pos += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_ce_qui_n_est_pas_jpeg() {
        assert!(decode(b"not a jpeg", &JpegLimits::default()).is_err());
        assert!(!is_jpeg(&[0x89, b'P']));
    }

    #[test]
    fn en_tete_geante_refusee() {
        // SOF0 announcing 65535 x 65535, 1 component.
        let d = [0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0xFF, 0xFF, 0xFF, 0xFF, 1, 1, 0x11, 0];
        assert_eq!(decode(&d, &JpegLimits::default()).unwrap_err(), GfxError::TooLarge);
    }

    #[test]
    fn tronque_ne_panique_pas() {
        let d = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00];
        assert!(decode(&d, &JpegLimits::default()).is_err());
    }

    #[test]
    fn progressif_est_signale_non_supporte() {
        let d = [0xFF, 0xD8, 0xFF, 0xC2, 0x00, 0x04, 0, 0];
        assert!(matches!(decode(&d, &JpegLimits::default()), Err(GfxError::Unsupported(_))));
    }
}

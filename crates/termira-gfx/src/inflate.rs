//! DEFLATE (RFC 1951) and zlib (RFC 1950) decompression, written for this project.
//!
//! Huffman decoding follows the canonical “counts + symbols” method; the output size
//! is bounded by the caller to avoid decompression bombs.

use crate::checksum::adler32;

/// Decompression errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateError {
    /// The data ends before the end of the stream.
    Truncated,
    /// Malformed stream.
    Invalid(&'static str),
    /// The output would exceed the requested limit.
    TooLarge,
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    cnt: u32,
}

impl Bits<'_> {
    fn bits(&mut self, need: u32) -> Result<u32, InflateError> {
        let mut v = self.buf;
        while self.cnt < need {
            let b = *self.data.get(self.pos).ok_or(InflateError::Truncated)?;
            self.pos += 1;
            v |= (b as u32) << self.cnt;
            self.cnt += 8;
        }
        self.buf = v >> need;
        self.cnt -= need;
        Ok(v & ((1u32 << need) - 1))
    }
}

struct Huffman {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, InflateError> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        let mut left: i32 = 1;
        for c in count.iter().skip(1) {
            left = (left << 1) - *c as i32;
            if left < 0 {
                return Err(InflateError::Invalid("over-subscribed Huffman code"));
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Huffman { count, symbol })
    }

    fn decode(&self, br: &mut Bits) -> Result<u16, InflateError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= br.bits(1)? as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok(self.symbol[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(InflateError::Invalid("unknown Huffman code"))
    }
}

const LBASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn codes(br: &mut Bits, out: &mut Vec<u8>, max: usize, lit: &Huffman, dist: &Huffman) -> Result<(), InflateError> {
    loop {
        let sym = lit.decode(br)? as usize;
        match sym {
            0..=255 => {
                if out.len() >= max {
                    return Err(InflateError::TooLarge);
                }
                out.push(sym as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let i = sym - 257;
                let len = LBASE[i] as usize + br.bits(LEXT[i] as u32)? as usize;
                let ds = dist.decode(br)? as usize;
                if ds >= 30 {
                    return Err(InflateError::Invalid("illegal distance symbol"));
                }
                let d = DBASE[ds] as usize + br.bits(DEXT[ds] as u32)? as usize;
                if d > out.len() {
                    return Err(InflateError::Invalid("distance too large"));
                }
                if out.len() + len > max {
                    return Err(InflateError::TooLarge);
                }
                let start = out.len() - d;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
            }
            _ => return Err(InflateError::Invalid("illegal length symbol")),
        }
    }
}

fn fixed_tables() -> Result<(Huffman, Huffman), InflateError> {
    let mut l = [0u8; 288];
    for (i, v) in l.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    Ok((Huffman::new(&l)?, Huffman::new(&[5u8; 30])?))
}

fn dynamic_tables(br: &mut Bits) -> Result<(Huffman, Huffman), InflateError> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nlen = br.bits(5)? as usize + 257;
    let ndist = br.bits(5)? as usize + 1;
    let ncode = br.bits(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(InflateError::Invalid("too many codes"));
    }
    let mut lengths = [0u8; 19];
    for &o in ORDER.iter().take(ncode) {
        lengths[o] = br.bits(3)? as u8;
    }
    let lencode = Huffman::new(&lengths)?;
    let mut idx = 0;
    let mut lens = [0u8; 320];
    while idx < nlen + ndist {
        let sym = lencode.decode(br)?;
        if sym < 16 {
            lens[idx] = sym as u8;
            idx += 1;
        } else {
            let (prev, rep) = match sym {
                16 => {
                    if idx == 0 {
                        return Err(InflateError::Invalid("repeat with no previous length"));
                    }
                    (lens[idx - 1], 3 + br.bits(2)? as usize)
                }
                17 => (0, 3 + br.bits(3)? as usize),
                _ => (0, 11 + br.bits(7)? as usize),
            };
            if idx + rep > nlen + ndist {
                return Err(InflateError::Invalid("too many lengths"));
            }
            for _ in 0..rep {
                lens[idx] = prev;
                idx += 1;
            }
        }
    }
    if lens[256] == 0 {
        return Err(InflateError::Invalid("missing end-of-block code"));
    }
    Ok((Huffman::new(&lens[..nlen])?, Huffman::new(&lens[nlen..nlen + ndist])?))
}

/// Decompresses a raw DEFLATE stream. Returns `(output, bytes consumed)`.
pub fn inflate(data: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), InflateError> {
    let mut br = Bits { data, pos: 0, buf: 0, cnt: 0 };
    let mut out = Vec::new();
    loop {
        let last = br.bits(1)?;
        match br.bits(2)? {
            0 => {
                br.buf = 0;
                br.cnt = 0;
                let h = data.get(br.pos..br.pos + 4).ok_or(InflateError::Truncated)?;
                let len = u16::from_le_bytes([h[0], h[1]]) as usize;
                if u16::from_le_bytes([h[2], h[3]]) != !(len as u16) {
                    return Err(InflateError::Invalid("inconsistent stored block"));
                }
                br.pos += 4;
                let body = data.get(br.pos..br.pos + len).ok_or(InflateError::Truncated)?;
                if out.len() + len > max_out {
                    return Err(InflateError::TooLarge);
                }
                out.extend_from_slice(body);
                br.pos += len;
            }
            1 => {
                let (l, d) = fixed_tables()?;
                codes(&mut br, &mut out, max_out, &l, &d)?;
            }
            2 => {
                let (l, d) = dynamic_tables(&mut br)?;
                codes(&mut br, &mut out, max_out, &l, &d)?;
            }
            _ => return Err(InflateError::Invalid("illegal block type")),
        }
        if last == 1 {
            return Ok((out, br.pos));
        }
    }
}

/// Decompresses a zlib stream (header, DEFLATE, Adler-32 checked).
pub fn zlib_decompress(data: &[u8], max_out: usize) -> Result<Vec<u8>, InflateError> {
    if data.len() < 2 {
        return Err(InflateError::Truncated);
    }
    let (cmf, flg) = (data[0], data[1]);
    if cmf & 0x0F != 8 || cmf >> 4 > 7 || (((cmf as u16) << 8) | flg as u16) % 31 > 0 {
        return Err(InflateError::Invalid("invalid zlib header"));
    }
    if flg & 0x20 != 0 {
        return Err(InflateError::Invalid("zlib dictionary not supported"));
    }
    let (out, used) = inflate(&data[2..], max_out)?;
    let tail = data.get(2 + used..2 + used + 4).ok_or(InflateError::Truncated)?;
    if u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]]) != adler32(&out) {
        return Err(InflateError::Invalid("incorrect Adler-32"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fixed-Huffman zlib stream of “hello hello hello hello” (external reference, checked by the test).
    const Z: [u8; 16] = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03, 0x08, 0xb1];

    #[test]
    fn bloc_fixe_connu() {
        assert_eq!(zlib_decompress(&Z, 100).unwrap(), b"hello hello hello hello");
        assert_eq!(zlib_decompress(&Z, 5), Err(InflateError::TooLarge));
    }

    #[test]
    fn troncature_et_corruption() {
        for n in 0..Z.len() {
            assert!(zlib_decompress(&Z[..n], 100).is_err());
        }
        let mut bad = Z;
        bad[15] ^= 1;
        assert!(zlib_decompress(&bad, 100).is_err());
    }
}
